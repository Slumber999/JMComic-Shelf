//! 本地库索引：把「扫盘 + 解析元数据」的结果缓存成一份快照
//!
//! 之前 `create_id_to_dir_map` 每次调用都要 WalkDir 整个下载目录、再把每个元数据反序列化成
//! `serde_json::Value` 取 id，而它被每次搜索 / 收藏翻页 / 每周必看 / 打开章节调用；

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::{Duration, Instant, SystemTime},
};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use walkdir::WalkDir;

use crate::extensions::{AppHandleExt, WalkDirEntryExt};

/// 快照最长有效期：即使某个改动点漏了 invalidate，最多 60 秒后也会自愈
const SNAPSHOT_TTL: Duration = Duration::from_secs(60);

/// 元数据里真正需要的字段；其它字段（章节表、相关推荐）反序列化时会被跳过，
/// 比"先解析成 serde_json::Value 再取字段"快很多
#[derive(Debug, Default, Deserialize, Serialize, Clone)]
struct MetadataLite {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Debug)]
struct Snapshot {
    download_dir: PathBuf,
    export_dir: PathBuf,
    /// 下载目录里的元数据文件 + 修改时间（按修改时间倒序）
    download_metadata: Vec<(PathBuf, SystemTime)>,
    /// 漫画ID -> (漫画目录, 漫画名)
    dir_by_id: HashMap<i64, (PathBuf, String)>,
    /// 导出目录里同样建一份：空间统计要按漫画归属算占用
    export_dir_by_id: HashMap<i64, (PathBuf, String)>,
    /// 下载目录 + 导出目录合并去重后的标签：标签云两个目录共用这一份
    all_tags: Vec<LocalTag>,
    /// 漫画ID -> 标签：收藏夹补标签时，已下载 / 已导出的这本可以直接用，不请求接口
    tags_by_id: HashMap<i64, Vec<String>>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    modified: SystemTime,
    size: u64,
    lite: MetadataLite,
}

#[derive(Default)]
struct Index {
    snapshot: Option<Arc<Snapshot>>,
    records: HashMap<PathBuf, Record>,
    dirty: HashSet<PathBuf>,
    checked: Option<Instant>,
    force: bool,
}

static INDEX: LazyLock<Mutex<Index>> = LazyLock::new(Default::default);

/// 标签 + 出现次数（"我的口味"标签云用）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalTag {
    pub name: String,
    pub count: u32,
}

pub fn invalidate() {
    INDEX.lock().force = true;
}

pub fn changed(dir: &Path) {
    INDEX.lock().dirty.insert(dir.join("元数据.json"));
}

fn snapshot(app: &AppHandle) -> Arc<Snapshot> {
    let (download, export) = {
        let config = app.get_config();
        let config = config.read();
        (config.download_dir.clone(), config.export_dir.clone())
    };
    let mut index = INDEX.lock();
    let same = index
        .snapshot
        .as_ref()
        .is_some_and(|s| s.download_dir == download && s.export_dir == export);
    let scan = !same || index.force || index.checked.is_none_or(|t| t.elapsed() >= SNAPSHOT_TTL);
    if !scan && index.dirty.is_empty() {
        return index.snapshot.as_ref().unwrap().clone();
    }
    let cache = app
        .path()
        .app_cache_dir()
        .ok()
        .map(|dir| dir.join("local-index-v1.json"));
    if index.snapshot.is_none() && !index.force {
        // 缓存只提供解析结果。可访问路径始终来自当前目录扫描。
        if let Some(records) = cache
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        {
            index.records = records;
        }
    }
    let mut updated = false;
    if scan {
        let mut previous = std::mem::take(&mut index.records);
        for root in [&download, &export] {
            for (path, modified) in collect_metadata_files(root) {
                let Ok(meta) = path.metadata() else { continue };
                let old = previous.remove(&path).filter(|item| {
                    !index.force
                        && !index.dirty.contains(&path)
                        && item.modified == modified
                        && item.size == meta.len()
                });
                if let Some(record) = old {
                    index.records.insert(path, record);
                } else if let Some(lite) = parse_metadata_lite(&path) {
                    index.records.insert(
                        path,
                        Record {
                            modified,
                            size: meta.len(),
                            lite,
                        },
                    );
                    updated = true;
                } else {
                    updated = true;
                }
            }
        }
        updated |= !previous.is_empty() || index.force;
        index.force = false;
        index.checked = Some(Instant::now());
        index.dirty.clear();
    } else {
        for path in std::mem::take(&mut index.dirty) {
            if !path.starts_with(&download) && !path.starts_with(&export) {
                continue;
            }
            if let Some(old) = index.records.get(&path) {
                if path
                    .metadata()
                    .is_ok_and(|m| m.len() == old.size && m.modified().ok() == Some(old.modified))
                {
                    continue;
                }
            }
            index.records.remove(&path);
            updated = true;
            if let Ok(meta) = path.metadata() {
                if let Some(lite) = parse_metadata_lite(&path) {
                    index.records.insert(
                        path,
                        Record {
                            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                            size: meta.len(),
                            lite,
                        },
                    );
                }
            }
        }
    }
    if updated {
        if let Some(path) = cache {
            if let Ok(data) = serde_json::to_string(&index.records) {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(err) = crate::utils::write_file_atomic(&path, &data) {
                    tracing::warn!("本地索引缓存写入失败: {err}");
                }
            }
        }
    }
    if !same || updated {
        index.snapshot = Some(Arc::new(build_snapshot(&download, &export, &index.records)));
    }
    index.snapshot.as_ref().unwrap().clone()
}

fn build_snapshot(
    download_dir: &Path,
    export_dir: &Path,
    records: &HashMap<PathBuf, Record>,
) -> Snapshot {
    let files = |root: &Path| {
        let mut files: Vec<_> = records
            .iter()
            .filter(|(p, _)| p.starts_with(root))
            .map(|(p, r)| (p.clone(), r.modified))
            .collect();
        files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        files
    };
    let download_metadata = files(download_dir);
    let mut dir_by_id: HashMap<i64, (PathBuf, String)> = HashMap::new();
    let mut download_tags: HashMap<i64, Vec<String>> = HashMap::new();
    for (path, _) in &download_metadata {
        let lite = &records[path].lite;
        let Some(dir) = path.parent() else {
            continue;
        };
        // 同一本漫画可能有多个版本目录，只保留第一个（和 get_downloaded_comics 的取舍一致）
        dir_by_id
            .entry(lite.id)
            .or_insert_with(|| (dir.to_path_buf(), lite.name.clone()));
        download_tags
            .entry(lite.id)
            .or_insert_with(|| lite.tags.clone());
    }

    // 导出目录：统计标签，同时记住每本漫画的目录（按漫画ID去重）
    let mut export_tags: HashMap<i64, Vec<String>> = HashMap::new();
    let mut export_dir_by_id: HashMap<i64, (PathBuf, String)> = HashMap::new();
    for (path, _) in files(export_dir) {
        let lite = &records[&path].lite;
        let Some(dir) = path.parent() else {
            continue;
        };
        export_dir_by_id
            .entry(lite.id)
            .or_insert_with(|| (dir.to_path_buf(), lite.name.clone()));
        export_tags
            .entry(lite.id)
            .or_insert_with(|| lite.tags.clone());
    }

    // 标签云两个目录共用：按漫画ID合并，同一本两个目录都有也只算一次
    let mut tags_by_id = export_tags;
    for (id, tags) in download_tags {
        tags_by_id.entry(id).or_insert(tags);
    }

    Snapshot {
        download_dir: download_dir.to_path_buf(),
        export_dir: export_dir.to_path_buf(),
        download_metadata,
        dir_by_id,
        export_dir_by_id,
        all_tags: count_tags(tags_by_id.clone()),
        tags_by_id,
    }
}

/// 收集目录下所有漫画元数据文件（路径 + 修改时间）
fn collect_metadata_files(root: &Path) -> Vec<(PathBuf, SystemTime)> {
    if !root.exists() {
        return Vec::new();
    }

    WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(WalkDirEntryExt::is_comic_metadata)
        .map(|entry| {
            let modified = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (entry.path().to_path_buf(), modified)
        })
        .collect()
}

fn parse_metadata_lite(path: &Path) -> Option<MetadataLite> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<MetadataLite>(&text).ok()
}

/// 把"每本漫画的标签"汇总成"标签 -> 出现次数"，按次数倒序（次数相同按名字排）
pub(crate) fn count_tags(per_comic: HashMap<i64, Vec<String>>) -> Vec<LocalTag> {
    let mut counter: HashMap<String, u32> = HashMap::new();
    for tags in per_comic.into_values() {
        for tag in tags {
            if tag
                .chars()
                .all(|c| c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}'))
            {
                continue;
            }
            *counter.entry(tag).or_insert(0) += 1;
        }
    }

    let mut tags: Vec<LocalTag> = counter
        .into_iter()
        .map(|(name, count)| LocalTag { name, count })
        .collect();
    tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    tags
}

/// 漫画ID -> 漫画下载目录（用于判断"这本是否已经下载过"）
pub fn id_to_dir_map(app: &AppHandle) -> HashMap<i64, PathBuf> {
    snapshot(app)
        .dir_by_id
        .iter()
        .map(|(id, (dir, _))| (*id, dir.clone()))
        .collect()
}

/// 下载目录里的漫画：(ID, 漫画名, 漫画目录)
pub fn download_comics(app: &AppHandle) -> Vec<(i64, String, PathBuf)> {
    snapshot(app)
        .dir_by_id
        .iter()
        .map(|(id, (dir, name))| (*id, name.clone(), dir.clone()))
        .collect()
}

/// 漫画ID -> (漫画下载目录, 漫画名)：本地已经下载过就不用再请求接口拿名字了
pub fn comic_dir_and_name(app: &AppHandle, comic_id: i64) -> Option<(PathBuf, String)> {
    snapshot(app).dir_by_id.get(&comic_id).cloned()
}

/// 导出目录里的漫画：(ID, 漫画名, 漫画目录)
pub fn export_comics(app: &AppHandle) -> Vec<(i64, String, PathBuf)> {
    snapshot(app)
        .export_dir_by_id
        .iter()
        .map(|(id, (dir, name))| (*id, name.clone(), dir.clone()))
        .collect()
}

/// 漫画ID -> (漫画导出目录, 漫画名)
pub fn export_comic_dir_and_name(app: &AppHandle, comic_id: i64) -> Option<(PathBuf, String)> {
    snapshot(app).export_dir_by_id.get(&comic_id).cloned()
}

/// 导出目录里的漫画ID集合，用来判断"这本是否已经导出过"
pub fn exported_id_set(app: &AppHandle) -> HashSet<i64> {
    snapshot(app).export_dir_by_id.keys().copied().collect()
}

/// 下载目录 + 导出目录共用的一份标签统计（标签云用）
pub fn all_local_tags(app: &AppHandle) -> Vec<LocalTag> {
    snapshot(app).all_tags.clone()
}

/// 漫画ID -> 标签：本地元数据里已经有标签的漫画（补收藏夹标签时可以不请求接口）
pub fn comic_tags(app: &AppHandle, comic_id: i64) -> Option<Vec<String>> {
    snapshot(app).tags_by_id.get(&comic_id).cloned()
}

pub fn download_metadata_files(app: &AppHandle) -> Vec<(PathBuf, SystemTime)> {
    snapshot(app).download_metadata.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_metadata_lite_should_only_need_id_name_tags() {
        let path = std::env::temp_dir().join(format!(
            "jmcomic-shelf-metadata-lite-{}.json",
            uuid::Uuid::new_v4()
        ));
        let json = r#"{
            "id": 123456,
            "name": "测试漫画",
            "tags": ["标签A", "标签B"],
            "chapter_infos": [{"chapter_id": 1, "chapter_title": "第1话", "order": 1}],
            "related_list": [{"id": 2, "name": "别的漫画"}],
            "unknown_field": {"nested": [1, 2, 3]}
        }"#;
        std::fs::write(&path, json).unwrap();

        let lite = parse_metadata_lite(&path).unwrap();
        assert_eq!(lite.id, 123456);
        assert_eq!(lite.name, "测试漫画");
        assert_eq!(lite.tags, vec!["标签A", "标签B"]);

        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn count_tags_skips_blank_names() {
        let names = ["", " \t", "　", " \u{200b} ", "\u{feff}", "3P", "A B"];
        let tags = count_tags(HashMap::from([(1, names.map(String::from).to_vec())]));
        assert_eq!(
            tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["3P", "A B"]
        );
    }

    #[test]
    fn count_tags_should_dedupe_per_comic_and_sort_by_count() {
        let mut per_comic: HashMap<i64, Vec<String>> = HashMap::new();
        per_comic.insert(1, vec!["A".to_string(), "B".to_string()]);
        per_comic.insert(2, vec!["A".to_string()]);
        per_comic.insert(3, vec!["A".to_string(), "C".to_string()]);

        let tags = count_tags(per_comic);
        assert_eq!(
            tags,
            vec![
                LocalTag {
                    name: "A".to_string(),
                    count: 3
                },
                LocalTag {
                    name: "B".to_string(),
                    count: 1
                },
                LocalTag {
                    name: "C".to_string(),
                    count: 1
                },
            ]
        );
    }

    #[test]
    fn collect_metadata_files_should_ignore_missing_dir() {
        let missing = std::env::temp_dir().join("jmcomic-shelf-not-exist-dir");
        assert!(collect_metadata_files(&missing).is_empty());
    }
}
