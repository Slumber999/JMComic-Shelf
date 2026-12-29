use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::LazyLock,
};

use eyre::WrapErr;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};

use crate::{
    errors::{CommandError, CommandResult},
    responses::{CategoryRespData, CategorySubRespData},
    types::{Comic, ComicInFavorite},
};

const FILE_NAME: &str = "temp-favorites.json";
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct TempFile {
    version: u32,
    comics: Vec<Comic>,
}

impl Default for TempFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            comics: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TempFavoriteInput {
    pub id: i64,
    pub name: String,
    pub author: String,
}

/// 导出用：只保留 id / 名称 / 作者，和收藏索引备份同构
pub fn backup_entries(app: &AppHandle) -> eyre::Result<Vec<TempFavoriteInput>> {
    let file = load(app)?;
    Ok(file
        .comics
        .iter()
        .map(|comic| TempFavoriteInput {
            id: comic.id,
            name: if comic.name.is_empty() {
                format!("JM{}", comic.id)
            } else {
                comic.name.clone()
            },
            author: comic.author.join("、"),
        })
        .collect())
}

/// 数据页统计：文件字节数 + 条目数
pub fn stats(app: &AppHandle) -> (u64, u32) {
    let bytes = path(app)
        .ok()
        .and_then(|path| fs::metadata(path).ok())
        .map_or(0, |meta| meta.len());
    let count = u32::try_from(load_for_display(app).comics.len()).unwrap_or(u32::MAX);
    (bytes, count)
}
static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn path(app: &AppHandle) -> eyre::Result<PathBuf> {
    Ok(app
        .path()
        .app_data_dir()
        .wrap_err("获取应用数据目录失败")?
        .join(FILE_NAME))
}

fn load(app: &AppHandle) -> eyre::Result<TempFile> {
    crate::utils::read_json_or_default(&path(app)?)
}

fn load_for_display(app: &AppHandle) -> TempFile {
    load(app).unwrap_or_else(|err| {
        tracing::error!(message = ?err, "读取临时收藏夹失败");
        TempFile::default()
    })
}

fn save(app: &AppHandle, file: &TempFile) -> eyre::Result<()> {
    let text = serde_json::to_string_pretty(file)?;
    crate::utils::write_file_atomic(&path(app)?, &text).wrap_err("写入临时收藏夹失败")
}

fn to_in_favorite(comic: &Comic) -> ComicInFavorite {
    ComicInFavorite {
        id: comic.id,
        author: comic.author.join("、"),
        description: if comic.description.is_empty() {
            None
        } else {
            Some(comic.description.clone())
        },
        name: if comic.name.is_empty() {
            format!("JM{}", comic.id)
        } else {
            comic.name.clone()
        },
        latest_ep: None,
        latest_ep_aid: None,
        image: String::new(),
        category: CategoryRespData::default(),
        category_sub: CategorySubRespData::default(),
        is_downloaded: comic.is_downloaded.unwrap_or(false),
        is_exported: false,
        comic_download_dir: comic.comic_download_dir.clone().unwrap_or_default(),
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_temp_favorites(app: AppHandle) -> Vec<ComicInFavorite> {
    let _guard = LOCK.lock();
    load_for_display(&app)
        .comics
        .iter()
        .map(to_in_favorite)
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn add_temp_favorite(app: AppHandle, comic: Comic) -> CommandResult<()> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    file.comics.retain(|item| item.id != comic.id);
    file.comics.insert(0, comic);
    save(&app, &file).map_err(|err| CommandError::from("收藏到临时收藏夹失败", err))
}

#[tauri::command]
#[specta::specta]
pub fn remove_temp_favorite(app: AppHandle, comic_id: i64) -> CommandResult<()> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    let before = file.comics.len();
    file.comics.retain(|item| item.id != comic_id);
    if file.comics.len() == before {
        return Ok(());
    }
    save(&app, &file).map_err(|err| CommandError::from("从临时收藏夹移除失败", err))
}

/// 只把本次移除的条目返回给短时撤销提示。后继条目用作锚点，期间新增的收藏仍在最前面。
#[derive(Debug, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RemovedTempFavorite {
    comic: Comic,
    next_id: Option<i64>,
}

fn take_selected(comics: &mut Vec<Comic>, ids: &HashSet<i64>) -> Vec<RemovedTempFavorite> {
    let mut removed = Vec::new();
    let mut kept = Vec::with_capacity(comics.len());
    for comic in comics.drain(..).rev() {
        if ids.contains(&comic.id) {
            removed.push(RemovedTempFavorite {
                comic,
                next_id: kept.last().map(|item: &Comic| item.id),
            });
        } else {
            kept.push(comic);
        }
    }
    kept.reverse();
    removed.reverse();
    *comics = kept;
    removed
}

fn restore_removed(comics: &mut Vec<Comic>, removed: Vec<RemovedTempFavorite>) -> usize {
    let existing = comics.iter().map(|item| item.id).collect::<HashSet<_>>();
    let mut known = existing.clone();
    let mut groups: HashMap<Option<i64>, Vec<Comic>> = HashMap::new();
    for item in removed {
        if known.insert(item.comic.id) {
            let anchor = item.next_id.filter(|id| existing.contains(id));
            groups.entry(anchor).or_default().push(item.comic);
        }
    }
    let mut merged = Vec::with_capacity(known.len());
    for comic in comics.drain(..) {
        if let Some(entries) = groups.remove(&Some(comic.id)) {
            merged.extend(entries);
        }
        merged.push(comic);
    }
    if let Some(entries) = groups.remove(&None) {
        merged.extend(entries);
    }
    *comics = merged;
    known.len() - existing.len()
}

#[tauri::command]
#[specta::specta]
pub fn remove_temp_favorites(
    app: AppHandle,
    comic_ids: Vec<i64>,
) -> CommandResult<Vec<RemovedTempFavorite>> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    let removed = take_selected(&mut file.comics, &comic_ids.into_iter().collect());
    if !removed.is_empty() {
        save(&app, &file).map_err(|err| CommandError::from("从临时收藏夹移除失败", err))?;
    }
    Ok(removed)
}

#[tauri::command]
#[specta::specta]
pub fn restore_temp_favorites(
    app: AppHandle,
    entries: Vec<RemovedTempFavorite>,
) -> CommandResult<usize> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    let added = restore_removed(&mut file.comics, entries);
    if added > 0 {
        save(&app, &file).map_err(|err| CommandError::from("还原临时收藏夹失败", err))?;
    }
    Ok(added)
}

/// 合并导入条目：按 id 去重，返回新增数量
pub fn merge_entries(app: &AppHandle, entries: Vec<TempFavoriteInput>) -> eyre::Result<usize> {
    let _guard = LOCK.lock();
    let mut file = load(app)?;
    let added = append_unique(&mut file.comics, entries);
    if added > 0 {
        save(app, &file)?;
    }
    Ok(added)
}

fn append_unique(comics: &mut Vec<Comic>, entries: Vec<TempFavoriteInput>) -> usize {
    let before = comics.len();
    let mut known: HashSet<_> = comics.iter().map(|item| item.id).collect();
    for entry in entries {
        if !known.insert(entry.id) {
            continue;
        }
        let author = if entry.author.trim().is_empty() {
            Vec::new()
        } else {
            vec![entry.author]
        };
        comics.push(Comic {
            id: entry.id,
            name: entry.name,
            author,
            ..Default::default()
        });
    }
    comics.len() - before
}

/// 导入收藏索引：只合并进临时收藏夹，按 id 去重，不向官方发任何请求
#[tauri::command]
#[specta::specta]
pub fn import_temp_favorites(
    app: AppHandle,
    entries: Vec<TempFavoriteInput>,
) -> CommandResult<usize> {
    merge_entries(&app, entries).map_err(|err| CommandError::from("导入临时收藏夹失败", err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_keeps_order_metadata_and_later_additions() {
        let book = |id| Comic {
            id,
            name: format!("title-{id}"),
            ..Default::default()
        };
        let mut comics: Vec<_> = (1..=6).map(book).collect();
        let removed = take_selected(&mut comics, &HashSet::from([1, 2, 4, 6]));
        assert_eq!(comics, vec![book(3), book(5)]);
        comics.insert(0, book(7));
        assert_eq!(restore_removed(&mut comics, removed), 4);
        assert_eq!(comics, [7, 1, 2, 3, 4, 5, 6].map(book));
        let removed = take_selected(&mut comics, &HashSet::from([2]));
        comics.insert(
            0,
            Comic {
                id: 2,
                ..Default::default()
            },
        );
        assert_eq!(restore_removed(&mut comics, removed), 0);
        assert_eq!(comics[0].name, "");
    }

    #[test]
    fn import_preserves_order_and_first_occurrence() {
        let mut comics = vec![Comic {
            id: 2,
            ..Default::default()
        }];
        let entries = [2, 4, 4, 1]
            .into_iter()
            .enumerate()
            .map(|(i, id)| TempFavoriteInput {
                id,
                name: i.to_string(),
                author: " ".into(),
            })
            .collect();
        assert_eq!(append_unique(&mut comics, entries), 2);
        assert_eq!(comics.iter().map(|c| c.id).collect::<Vec<_>>(), [2, 4, 1]);
        assert_eq!(comics[1].name, "1");
        assert!(comics[1].author.is_empty());
    }
}
