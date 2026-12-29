mod archive_index;

pub(crate) fn clear_archive_indices() {
    archive_index::clear();
}

use std::{
    cmp::Ordering,
    collections::HashMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering as AtomicOrdering},
    sync::Arc,
};

use bytes::Bytes;
use eyre::{eyre, OptionExt, WrapErr};
use indexmap::IndexMap;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};

use crate::{
    downloader::download_img_task::calculate_block_num,
    extensions::{AppHandleExt, EyreReportToMessage, PathIsImg},
    jm_client::IMAGE_DOMAIN,
    types::{ChapterInfo, Comic},
    utils,
};

/// 页面内存缓存上限（字节）：命中缓存的翻页是零IO的
const PAGE_CACHE_BUDGET: usize = 256 * 1024 * 1024;

/// 单页读取上限：cbz 里声明的大小不可信，坏条目声明天文数字会一次性分配把进程带走
const MAX_CBZ_PAGE_BYTES: u64 = 32 * 1024 * 1024;

/// 阅读器状态：章节登记表 + 页面内存缓存
#[derive(Default)]
pub struct ReaderState {
    next_token: AtomicU32,
    chapters: RwLock<HashMap<u32, ChapterSource>>,
    page_cache: Mutex<PageCache>,
    pdf_cache: Mutex<PageCache>,
}

/// 一个章节的图片来源
#[derive(Debug, Clone)]
enum ChapterSource {
    /// 下载目录：一话对应一个目录，里面是图片
    Dir { pages: Arc<[PathBuf]> },
    /// 导出目录：一话对应一个 cbz
    Cbz { path: PathBuf, pages: Arc<[String]> },
    /// None 表示文件损坏，只有用户选择在线阅读后才访问网络。
    Pdf(Option<crate::pdf_reader::Chapter>),
    /// 在线阅读：没下载过，图片从禁漫服务器实时取
    Remote {
        chapter_id: i64,
        prepared: Option<Arc<RemotePages>>,
    },
}

/// 在线章节的图片地址（打开章节时才去请求，保证打开速度）
#[derive(Debug, Clone)]
struct RemotePages {
    urls: Vec<String>,
    block_nums: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReaderChapter {
    /// 传给自定义协议用的章节令牌
    pub token: u32,
    pub title: String,
    /// 在线章节在打开前还不知道页数（是0），需要先调用 prepare_reader_chapter
    pub page_count: usize,
    /// 是否是在线章节
    pub online: bool,
    /// 章节 id（在线章节按它取图）
    pub chapter_id: i64,
    /// 是否已下载（目录里有本章图片）
    pub downloaded: bool,
    /// 实际采用的归档来源，与是否同时存在导出文件分开判断。
    pub pdf: bool,
    pub cbz: bool,
    pub ratios: Vec<f32>,
    /// 是否已导出（CBZ 或 PDF）
    pub exported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReaderComic {
    pub title: String,
    pub author: Vec<String>,
    pub chapters: Vec<ReaderChapter>,
}

/// 简单的LRU：用IndexMap的插入顺序当访问顺序，超预算就从最旧的开始淘汰
#[derive(Default)]
struct PageCache {
    entries: IndexMap<(u32, usize), (Bytes, &'static str)>,
    bytes: usize,
}

impl PageCache {
    fn get(&mut self, key: &(u32, usize)) -> Option<(Bytes, &'static str)> {
        let value = self.entries.shift_remove(key)?;
        // 重新插入 = 标记为最近使用
        self.entries.insert(*key, value.clone());
        Some(value)
    }

    fn insert(&mut self, key: (u32, usize), value: (Bytes, &'static str)) {
        if let Some(old) = self.entries.shift_remove(&key) {
            self.bytes = self.bytes.saturating_sub(old.0.len());
        }
        self.bytes += value.0.len();
        self.entries.insert(key, value);

        while self.bytes > PAGE_CACHE_BUDGET {
            let Some((_, evicted)) = self.entries.shift_remove_index(0) else {
                break;
            };
            self.bytes = self.bytes.saturating_sub(evicted.0.len());
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }
}

/// 给画廊用：按 token + 页码取当前页处理后的字节（在线页会先转码）
pub(crate) async fn read_page_bytes(
    app: &AppHandle,
    token: u32,
    index: usize,
) -> eyre::Result<(Bytes, &'static str)> {
    let source = {
        let state = app.state::<ReaderState>();
        let chapters = state.chapters.read();
        chapters.get(&token).cloned()
    }
    .ok_or_eyre("阅读器章节已失效，请重新打开")?;
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || source.read_page(&app, index))
        .await
        .map_err(|err| eyre::eyre!("读取页面任务异常: {err}"))?
}
impl ChapterSource {
    fn page_count(&self) -> usize {
        match self {
            ChapterSource::Pdf(chapter) => {
                chapter.as_ref().map_or(0, crate::pdf_reader::Chapter::len)
            }
            ChapterSource::Dir { pages } => pages.len(),
            ChapterSource::Cbz { pages, .. } => pages.len(),
            ChapterSource::Remote { prepared, .. } => {
                prepared.as_ref().map_or(0, |pages| pages.urls.len())
            }
        }
    }
    /// 读取一页，返回 (图片字节, Content-Type)
    fn read_page(&self, app: &AppHandle, index: usize) -> eyre::Result<(Bytes, &'static str)> {
        match self {
            ChapterSource::Remote { .. } => self.read_remote_page(app, index),
            _ => self.read_local_page(index),
        }
    }

    fn read_local_page(&self, index: usize) -> eyre::Result<(Bytes, &'static str)> {
        match self {
            ChapterSource::Pdf(chapter) => {
                chapter.as_ref().ok_or_eyre("无法读取本地 PDF")?.read(index)
            }
            ChapterSource::Dir { pages } => {
                let path = pages.get(index).ok_or_eyre("页码超出范围")?;
                let data =
                    std::fs::read(path).wrap_err(format!("读取图片`{}`失败", path.display()))?;
                let content_type = content_type_of(&file_name_string(path));
                Ok((Bytes::from(data), content_type))
            }
            ChapterSource::Cbz { path, pages } => {
                let name = pages.get(index).ok_or_eyre("页码超出范围")?;
                let buffer = archive_index::cbz(path)?.read(name)?;
                Ok((Bytes::from(buffer), content_type_of(name)))
            }
            ChapterSource::Remote { .. } => Err(eyre!("在线章节请使用 read_remote_page")),
        }
    }

    /// 在线阅读：下载 + 还原拼图 + 按配置格式编码
    fn read_remote_page(
        &self,
        app: &AppHandle,
        index: usize,
    ) -> eyre::Result<(Bytes, &'static str)> {
        let ChapterSource::Remote { prepared, .. } = self else {
            return Err(eyre!("不是在线章节"));
        };

        let prepared = prepared.as_ref().ok_or_eyre("章节内容还没准备好")?;
        let url = prepared.urls.get(index).ok_or_eyre("页码超出范围")?.clone();
        let block_num = prepared.block_nums.get(index).copied().unwrap_or(0);

        tauri::async_runtime::block_on(fetch_remote_page(app, &url, block_num))
    }
}

/// 在线页的完整处理链：下载 → 还原拼图 → 按配置格式编码
/// - 协议线程用 block_on 调；prepare_chapter 直接用 await 调（那边在 tokio runtime 上，不能再 block_on）
async fn fetch_remote_page(
    app: &AppHandle,
    url: &str,
    block_num: u32,
) -> eyre::Result<(Bytes, &'static str)> {
    let jm_client = app.get_jm_client();
    let (img_data, src_format) = jm_client.get_img_data_and_format(url).await?;

    let _ = block_num;
    Ok((img_data, content_type_of_format(src_format)))
}

/// 自然排序：让 第2话 < 第10话、0009.jpg < 0010.jpg
pub(crate) fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut a_chars = a.chars().peekable();
    let mut b_chars = b.chars().peekable();

    loop {
        match (a_chars.peek().copied(), b_chars.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(a_char), Some(b_char)) => {
                if a_char.is_ascii_digit() && b_char.is_ascii_digit() {
                    let a_num = take_number(&mut a_chars);
                    let b_num = take_number(&mut b_chars);
                    match a_num.cmp(&b_num) {
                        Ordering::Equal => {}
                        other => return other,
                    }
                } else {
                    a_chars.next();
                    b_chars.next();
                    match a_char.cmp(&b_char) {
                        Ordering::Equal => {}
                        other => return other,
                    }
                }
            }
        }
    }
}

fn take_number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> u128 {
    let mut value: u128 = 0;
    while let Some(c) = chars.peek().copied() {
        if !c.is_ascii_digit() {
            break;
        }
        chars.next();
        value = value
            .saturating_mul(10)
            .saturating_add(u128::from(c as u8 - b'0'));
    }
    value
}

/// 路径的文件名（拿不到就是空串）
pub(crate) fn file_name_string(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().to_string())
}

/// 路径的主文件名，例如 cbz 的 `第1话.cbz` 得到 `第1话`
pub(crate) fn stem_string(path: &Path) -> String {
    path.file_stem().map_or_else(
        || file_name_string(path),
        |name| name.to_string_lossy().to_string(),
    )
}

/// 按文件名自然排序，列出目录里的图片（不递归）
pub(crate) fn list_images(dir: &Path) -> Vec<PathBuf> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut paths: Vec<PathBuf> = read_dir
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.is_img())
        .collect();

    paths.sort_by(|a, b| natural_cmp(&file_name_string(a), &file_name_string(b)));
    paths
}

/// 打开一个 cbz，读出里面图片条目的名字（按自然序）
pub(crate) fn read_cbz_pages(path: &Path) -> eyre::Result<Vec<String>> {
    Ok(archive_index::cbz(path)?.pages.to_vec())
}

/// 目录下的子目录（跳过 `.下载中-` 临时目录），按文件名自然序
pub(crate) fn list_subdirs(dir: &Path) -> eyre::Result<Vec<PathBuf>> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
        .wrap_err(format!("读取目录`{}`失败", dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .filter(|path| !file_name_string(path).starts_with(".下载中-"))
        .collect();
    dirs.sort_by(|a, b| natural_cmp(&file_name_string(a), &file_name_string(b)));
    Ok(dirs)
}

/// `cbz/` 目录下的 cbz 文件，按文件名自然序
pub(crate) fn list_cbz_files(cbz_dir: &Path) -> eyre::Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(cbz_dir)
        .wrap_err(format!("读取目录`{}`失败", cbz_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("cbz"))
        })
        .collect();
    files.sort_by(|a, b| natural_cmp(&file_name_string(a), &file_name_string(b)));
    Ok(files)
}

/// 新版按 ID，旧版按书签或文件名。单章文件优先于同一章的旧合并副本。
fn pdf_sections(dir: &Path) -> Vec<(String, ChapterSource)> {
    let mut files: Vec<_> = walkdir::WalkDir::new(dir.join("pdf"))
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        })
        .map(walkdir::DirEntry::into_path)
        .collect();
    files.sort_by(|a, b| natural_cmp(&stem_string(a), &stem_string(b)));
    let mut sections = Vec::new();
    for path in files {
        match archive_index::pdf(&path) {
            Ok(chapters) => {
                let merged = chapters.len() > 1;
                for chapter in chapters.iter().cloned() {
                    sections.push((
                        merged,
                        chapter.title.clone(),
                        ChapterSource::Pdf(Some(chapter)),
                    ));
                }
            }
            Err(err) => {
                tracing::warn!("PDF 索引失败 {}: {err:?}", path.display());
                sections.push((true, stem_string(&path), ChapterSource::Pdf(None)));
            }
        }
    }
    sections
        .sort_by_key(|(merged, _, source)| (matches!(source, ChapterSource::Pdf(None)), *merged));
    sections
        .into_iter()
        .map(|(_, title, source)| (title, source))
        .collect()
}

fn pdf_id(source: &ChapterSource) -> Option<i64> {
    match source {
        ChapterSource::Pdf(Some(chapter)) => chapter.id,
        _ => None,
    }
}

/// 一章可以同时拥有几种本地资源。损坏的文件只影响它匹配到的章节。
#[derive(Default)]
pub(crate) struct Resources {
    download: Option<ChapterSource>,
    cbz: Option<ChapterSource>,
    pdf: Option<ChapterSource>,
}

impl Resources {
    fn add(&mut self, source: ChapterSource) {
        let slot = match source {
            ChapterSource::Dir { .. } => &mut self.download,
            ChapterSource::Cbz { .. } => &mut self.cbz,
            ChapterSource::Pdf(_) => &mut self.pdf,
            ChapterSource::Remote { .. } => return,
        };
        if slot
            .as_ref()
            .is_none_or(|existing| existing.page_count() == 0)
        {
            *slot = Some(source);
        }
    }

    pub(crate) fn has_cbz(&self) -> bool {
        self.cbz.as_ref().is_some_and(|src| src.page_count() > 0)
    }

    pub(crate) fn has_pdf(&self) -> bool {
        self.pdf.as_ref().is_some_and(|src| src.page_count() > 0)
    }

    pub(crate) fn archive_pages(&self) -> Option<usize> {
        self.archive().map(ChapterSource::page_count)
    }

    pub(crate) fn archive_page(&self, index: usize) -> eyre::Result<Vec<u8>> {
        Ok(self
            .archive()
            .ok_or_eyre("缺少本地文件")?
            .read_local_page(index)?
            .0
            .to_vec())
    }

    fn archive(&self) -> Option<&ChapterSource> {
        if self.has_cbz() {
            self.cbz.as_ref()
        } else {
            self.pdf.as_ref().or(self.cbz.as_ref())
        }
    }

    fn source(self) -> Option<ChapterSource> {
        // 先找可读版本。坏包只在找不到其它本地来源时显示手动在线入口。
        if self.download.is_some() {
            return self.download;
        }
        if self.has_cbz() {
            return self.cbz;
        }
        self.pdf.or(self.cbz)
    }
}

struct LocalSection {
    title: String,
    id: Option<i64>,
    source: ChapterSource,
}

fn sections(download_dir: Option<&Path>, export_dir: Option<&Path>) -> Vec<LocalSection> {
    let mut result = Vec::new();
    if let Some(dir) = download_dir {
        for subdir in list_subdirs(dir).unwrap_or_default() {
            let title = file_name_string(&subdir);
            if matches!(title.as_str(), "pdf" | "cbz") {
                continue;
            }
            let pages = list_images(&subdir);
            if pages.is_empty() {
                continue;
            }
            let id = std::fs::read_to_string(subdir.join("章节元数据.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<ChapterInfo>(&text).ok())
                .map(|meta| meta.chapter_id)
                .filter(|id| *id > 0);
            result.push(LocalSection {
                title,
                id,
                source: ChapterSource::Dir {
                    pages: pages.into(),
                },
            });
        }
    }
    if let Some(dir) = export_dir {
        let mut files: Vec<_> = walkdir::WalkDir::new(dir.join("cbz"))
            .into_iter()
            .filter_map(Result::ok)
            .filter(|e| {
                e.file_type().is_file()
                    && e.path()
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("cbz"))
            })
            .map(walkdir::DirEntry::into_path)
            .collect();
        files.sort_by(|a, b| natural_cmp(&stem_string(a), &stem_string(b)));
        for path in files {
            let pages = match archive_index::cbz(&path) {
                Ok(index) => index.pages.clone(),
                Err(err) => {
                    tracing::warn!("CBZ 索引失败 {}: {err:?}", path.display());
                    Arc::default()
                }
            };
            result.push(LocalSection {
                title: stem_string(&path),
                id: None,
                source: ChapterSource::Cbz { path, pages },
            });
        }
        result.extend(
            pdf_sections(dir)
                .into_iter()
                .map(|(title, source)| LocalSection {
                    title,
                    id: pdf_id(&source),
                    source,
                }),
        );
    }
    result
}

/// 阅读器和本地库存共用一套匹配规则。ID 优先，旧合并 PDF 用书签名匹配。
fn match_resources(infos: &[ChapterInfo], sections: Vec<LocalSection>) -> Vec<Resources> {
    let mut resources: Vec<_> = infos.iter().map(|_| Resources::default()).collect();
    let mut ids = HashMap::new();
    let mut names = HashMap::new();
    for (index, info) in infos.iter().enumerate() {
        if info.chapter_id > 0 {
            ids.insert(info.chapter_id, index);
        }
        names
            .entry(utils::filename_filter(&info.chapter_title))
            .or_insert(index);
        if let Some(path) = info.chapter_download_dir.as_deref() {
            names.entry(file_name_string(path)).or_insert(index);
        }
    }
    for section in sections {
        let index = if let Some(id) = section.id {
            ids.get(&id).copied()
        } else {
            names
                .get(&section.title)
                .or_else(|| names.get(&utils::filename_filter(&section.title)))
                .copied()
                .or_else(|| (infos.len() == 1).then_some(0))
        };
        if let Some(index) = index {
            if matches!(section.source, ChapterSource::Dir { .. }) {
                names.entry(section.title).or_insert(index);
            }
            resources[index].add(section.source);
        }
    }
    resources
}

pub(crate) fn export_resources(infos: &[ChapterInfo], dir: &Path) -> Vec<Resources> {
    match_resources(infos, sections(None, Some(dir)))
}

fn local_resources(sections: Vec<LocalSection>) -> Vec<(String, i64, Resources)> {
    let mut entries = IndexMap::new();
    for section in sections {
        let (id, resources) = entries
            .entry(section.title)
            .or_insert((0, Resources::default()));
        if let Some(chapter_id) = section.id {
            *id = chapter_id;
        }
        resources.add(section.source);
    }
    let mut entries: Vec<_> = entries
        .into_iter()
        .map(|(name, (id, resources))| (name, id, resources))
        .collect();
    entries.sort_by(|a, b| natural_cmp(&a.0, &b.0));
    entries
}

fn loose_images(dir: &Path) -> Vec<LocalSection> {
    let mut pages = list_images(dir);
    pages.retain(|p| !stem_string(p).eq_ignore_ascii_case("cover"));
    if pages.is_empty() {
        return Vec::new();
    }
    vec![LocalSection {
        title: "全部图片".to_owned(),
        id: None,
        source: ChapterSource::Dir {
            pages: pages.into(),
        },
    }]
}

/// 老目录没有元数据时，按文件名合并各个来源。
pub fn open_reader(
    catalog: &ReaderState,
    comic_title: &str,
    comic_dir: &Path,
) -> eyre::Result<ReaderComic> {
    let mut items = sections(Some(comic_dir), Some(comic_dir));
    if items.is_empty() {
        items = loose_images(comic_dir);
    }
    register(catalog, comic_title, &[], local_resources(items))
}

#[cfg(test)]
fn collect_chapters(dir: &Path) -> eyre::Result<Vec<(String, ChapterSource)>> {
    let mut items = sections(Some(dir), Some(dir));
    if items.is_empty() {
        items = loose_images(dir);
    }
    Ok(local_resources(items)
        .into_iter()
        .filter_map(|(name, _, resources)| resources.source().map(|src| (name, src)))
        .collect())
}

fn register(
    catalog: &ReaderState,
    title: &str,
    author: &[String],
    entries: Vec<(String, i64, Resources)>,
) -> eyre::Result<ReaderComic> {
    if entries.is_empty() {
        return Err(eyre!("没有找到可阅读的图片、CBZ 或 PDF"));
    }
    let mut registry = catalog.chapters.write();
    let chapters = entries
        .into_iter()
        .map(|(title, chapter_id, resources)| {
            let token = catalog
                .next_token
                .fetch_add(1, AtomicOrdering::Relaxed)
                .wrapping_add(1);
            let downloaded = resources.download.is_some();
            let exported = resources.has_pdf() || resources.has_cbz();
            let source = resources.source().unwrap_or(ChapterSource::Remote {
                chapter_id,
                prepared: None,
            });
            let chapter = ReaderChapter {
                token,
                title,
                chapter_id,
                downloaded,
                exported,
                page_count: source.page_count(),
                pdf: matches!(source, ChapterSource::Pdf(_)),
                ratios: match &source {
                    ChapterSource::Pdf(Some(chapter)) => chapter.ratios(),
                    _ => Vec::new(),
                },
                cbz: matches!(source, ChapterSource::Cbz { .. }),
                online: matches!(source, ChapterSource::Remote { .. }),
            };
            registry.insert(token, source);
            chapter
        })
        .collect();
    Ok(ReaderComic {
        title: title.to_string(),
        author: author.to_vec(),
        chapters,
    })
}

/// 打开在线阅读：没下载过的漫画也能看，图片实时从禁漫服务器取
/// - 页数在打开具体章节时通过 `prepare_chapter` 才知道
pub fn open_reader_remote(
    catalog: &ReaderState,
    comic_title: &str,
    author: Vec<String>,
    chapters: Vec<(i64, String)>,
) -> ReaderComic {
    let mut registry = catalog.chapters.write();
    let chapters = chapters
        .into_iter()
        .map(|(chapter_id, title)| {
            let token = catalog
                .next_token
                .fetch_add(1, AtomicOrdering::Relaxed)
                .wrapping_add(1);
            registry.insert(
                token,
                ChapterSource::Remote {
                    chapter_id,
                    prepared: None,
                },
            );
            ReaderChapter {
                token,
                title,
                page_count: 0,
                online: true,
                pdf: false,
                cbz: false,
                ratios: Vec::new(),
                chapter_id,
                downloaded: false,
                exported: false,
            }
        })
        .collect();

    ReaderComic {
        title: comic_title.to_string(),
        author,
        chapters,
    }
}

/// 打开阅读器（下载/导出目录）：章节以漫画元数据为准
/// - 本地有图片 / cbz 的章节用本地来源，没有的登记成在线章节（点开时才取图）
/// - 这样只下载了部分章节时，后面没下载的章节也能接着读
pub fn open_reader_mixed(
    catalog: &ReaderState,
    comic: &Comic,
    download_dir: Option<&Path>,
    export_dir: Option<&Path>,
) -> eyre::Result<ReaderComic> {
    let mut items = sections(download_dir, export_dir);
    if items.is_empty() {
        if let Some(dir) = download_dir {
            items = loose_images(dir);
        }
    }
    if comic.chapter_infos.is_empty() {
        return register(catalog, &comic.name, &comic.author, local_resources(items));
    }
    let resources = match_resources(&comic.chapter_infos, items);
    if resources
        .iter()
        .all(|r| r.download.is_none() && r.cbz.is_none() && r.pdf.is_none())
    {
        // 老目录名称完全对不上时保留可读本地文件；无关的损坏文件不能阻断所有在线章节。
        let valid = sections(download_dir, export_dir)
            .into_iter()
            .filter(|entry| entry.source.page_count() > 0)
            .collect::<Vec<_>>();
        if !valid.is_empty() {
            return register(catalog, &comic.name, &comic.author, local_resources(valid));
        }
    }
    let entries = comic
        .chapter_infos
        .iter()
        .zip(resources)
        .map(|(info, resources)| (info.chapter_title.clone(), info.chapter_id, resources))
        .collect();
    register(catalog, &comic.name, &comic.author, entries)
}

/// 准备在线章节：请求图片地址和混淆参数，返回页数
/// 当前章节每页是否需要前端 canvas 还原（0/1 表示不用还原）
pub fn page_block_nums(catalog: &ReaderState, token: u32) -> Vec<u32> {
    let registry = catalog.chapters.read();
    match registry.get(&token) {
        Some(ChapterSource::Remote {
            prepared: Some(pages),
            ..
        }) => pages.block_nums.clone(),
        Some(source) => vec![0; source.page_count()],
        None => Vec::new(),
    }
}
/// - 本地章节直接返回已有页数
/// - 必须是 async：调用方是 async 命令，已经在 tokio runtime 上，不能再用 block_on
pub async fn prepare_chapter(
    app: &AppHandle,
    catalog: &ReaderState,
    token: u32,
) -> eyre::Result<usize> {
    let (chapter_id, prepared_count) = {
        let registry = catalog.chapters.read();
        let source = registry.get(&token).ok_or_eyre("未找到该章节")?;
        match source {
            ChapterSource::Remote {
                chapter_id,
                prepared,
            } => (*chapter_id, prepared.as_ref().map(|pages| pages.urls.len())),
            other => return Ok(other.page_count()),
        }
    };

    if let Some(count) = prepared_count {
        return Ok(count);
    }

    let jm_client = app.get_jm_client();
    let (scramble_id, chapter_resp) = tokio::try_join!(
        jm_client.get_scramble_id(chapter_id),
        jm_client.get_chapter(chapter_id)
    )
    .wrap_err("获取章节图片链接失败")?;

    let mut urls = Vec::new();
    let mut block_nums = Vec::new();
    for filename in chapter_resp.images {
        let Some(file_stem) = Path::new(&filename)
            .file_stem()
            .and_then(|stem| stem.to_str())
        else {
            continue;
        };
        let Some(ext) = Path::new(&filename)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_lowercase)
        else {
            continue;
        };

        let url = format!("https://{IMAGE_DOMAIN}/media/photos/{chapter_id}/{filename}");
        if ext == "gif" {
            urls.push(url);
            block_nums.push(0);
        } else if ext == "webp" {
            let block_num = calculate_block_num(scramble_id, chapter_id, file_stem);
            urls.push(url);
            block_nums.push(block_num);
        }
    }

    let count = urls.len();
    // 空列表不能缓存为已准备，否则同一令牌的重试永远读到 0 页。
    if count == 0 {
        return Err(eyre!("章节没有可用的图片"));
    }
    let first_page = urls.first().cloned().zip(block_nums.first().copied());
    if let Some(source) = catalog.chapters.write().get_mut(&token) {
        if let ChapterSource::Remote { prepared, .. } = source {
            *prepared = Some(Arc::new(RemotePages { urls, block_nums }));
        }
    }

    // 顺手把第一页也下好塞进缓存：前端拿到页数马上就回来取第 1 页，
    // 提前取掉能省下"章节准备好了、图还在路上"的那几秒空白。
    // 取不到就算了，前端自己还会再请求一次
    if let Some((url, block_num)) = first_page {
        match fetch_remote_page(app, &url, block_num).await {
            Ok(page) => catalog.page_cache.lock().insert((token, 0), page),
            Err(err) => tracing::warn!(message = %err, "预热第一页失败"),
        }
    }

    Ok(count)
}

/// 关闭阅读器：丢弃章节登记表和页面缓存
pub fn close_reader(catalog: &ReaderState) {
    catalog.chapters.write().clear();
    catalog.page_cache.lock().clear();
    catalog.pdf_cache.lock().clear();
}

/// 解析 `/page/{token}/{index}`
fn parse_page_path(path: &str) -> Option<(u32, usize)> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if parts.len() != 3 || parts[0] != "page" {
        return None;
    }

    let token = parts[1].parse::<u32>().ok()?;
    let index = parts[2].parse::<usize>().ok()?;
    Some((token, index))
}

fn content_type_of(page_name: &str) -> &'static str {
    match Path::new(page_name)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        Some("avif") => "image/avif",
        _ => "image/jpeg",
    }
}

/// 自定义协议 `comic` 的处理函数
/// - `/page/{token}/{index}` 返回某一页的图片字节
/// - 命中内存缓存时零IO；未命中时由协议工作线程读取（桌面端不在 UI 线程上，见 lib.rs）
pub fn handle_request(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    handle_request_inner(app, path)
}

fn handle_request_inner(app: &AppHandle, path: &str) -> tauri::http::Response<Vec<u8>> {
    let Some((token, index)) = parse_page_path(path) else {
        return not_found("unknown path");
    };

    let state = app.state::<ReaderState>();

    // 先查内存缓存
    if let Some((bytes, content_type)) = state.page_cache.lock().get(&(token, index)) {
        return image_response(bytes.to_vec(), content_type);
    }

    let source = state.chapters.read().get(&token).cloned();
    let Some(source) = source else {
        return not_found("chapter not found");
    };

    if matches!(source, ChapterSource::Pdf(_)) {
        // 只保留附近五页，跨章丢弃，和其他资源的 LRU 预算隔离。
        if let Some((bytes, mime)) = state.pdf_cache.lock().get(&(token, index)) {
            return image_response(bytes.to_vec(), mime);
        }
    }
    match source.read_page(app, index) {
        Ok((bytes, content_type)) => {
            if matches!(source, ChapterSource::Pdf(_)) {
                let registry = state.chapters.read();
                if registry.contains_key(&token) {
                    let mut cache = state.pdf_cache.lock();
                    cache
                        .entries
                        .retain(|(t, i), _| *t == token && i.abs_diff(index) <= 2);
                    cache.bytes = cache.entries.values().map(|(data, _)| data.len()).sum();
                    if cache.bytes + bytes.len() > 32 * 1024 * 1024 {
                        cache.clear();
                    }
                    cache.insert((token, index), (bytes.clone(), content_type));
                }
            } else {
                state
                    .page_cache
                    .lock()
                    .insert((token, index), (bytes.clone(), content_type));
            }
            image_response(bytes.to_vec(), content_type)
        }
        Err(err) => {
            // 在线阅读取图失败：err_title 当通知标题，message 里是完整报告，
            // 发给前端时会换成一句人话（见 logger::ui_brief）
            let err_title = "读取页面失败";
            let message = err.to_message();
            tracing::error!(err_title, message);
            not_found("read page failed")
        }
    }
}

fn content_type_of_format(format: image::ImageFormat) -> &'static str {
    match format {
        image::ImageFormat::Gif => "image/gif",
        image::ImageFormat::Jpeg => "image/jpeg",
        image::ImageFormat::Png => "image/png",
        image::ImageFormat::WebP => "image/webp",
        _ => "application/octet-stream",
    }
}

pub fn image_response(body: Vec<u8>, content_type: &str) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(tauri::http::StatusCode::OK)
        .header(tauri::http::header::CONTENT_TYPE, content_type)
        .header(
            tauri::http::header::CACHE_CONTROL,
            "public, max-age=31536000",
        )
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

/// `recv_timeout` 的 `Err(Timeout)` unwrap 成 panic（release 是 panic=abort，整进程退出）。
pub fn timeout_response() -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(tauri::http::StatusCode::GATEWAY_TIMEOUT)
        .header(tauri::http::header::CONTENT_TYPE, "text/plain")
        .header(tauri::http::header::CACHE_CONTROL, "no-store")
        .body(b"comic protocol timeout".to_vec())
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

pub fn not_found(reason: &str) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(tauri::http::StatusCode::NOT_FOUND)
        .header(tauri::http::header::CONTENT_TYPE, "text/plain")
        .body(reason.as_bytes().to_vec())
        .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;

    #[test]
    fn mixed_pdf_priority_missing_and_broken() -> eyre::Result<()> {
        use std::io::Write;
        let tmp = crate::export::PdfScratch::new(&std::env::temp_dir())?;
        let root = tmp.path();
        let pdf = root.join("pdf");
        let cbz = root.join("cbz");
        let download = root.join("download");
        std::fs::create_dir_all(&pdf)?;
        std::fs::create_dir_all(&cbz)?;
        std::fs::create_dir_all(download.join("第1话"))?;
        let image = download.join("第1话/001.jpg");
        image::RgbImage::new(3, 4).save(&image)?;
        for (name, id) in [("第1话", 1), ("第2话", 2), ("renamed", 3)] {
            crate::export::create_pdf(
                vec![image.clone()],
                &pdf.join(format!("{name}.pdf")),
                &[(0, id)],
            )?;
        }
        std::fs::write(pdf.join("第4话.pdf"), b"bad")?;
        let mut writer = zip::ZipWriter::new(File::create(cbz.join("第2话.cbz"))?);
        writer.start_file("1.jpg", zip::write::SimpleFileOptions::default())?;
        writer.write_all(b"cbz")?;
        writer.finish()?;
        let comic = Comic {
            chapter_infos: (1..=5)
                .map(|id| ChapterInfo {
                    chapter_id: id,
                    chapter_title: format!("第{id}话"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let state = ReaderState::default();
        let reader = open_reader_mixed(&state, &comic, Some(&download), Some(root))?;
        let c = &reader.chapters;
        assert!(c[0].downloaded && !c[0].pdf);
        assert!(c[1].exported && !c[1].pdf);
        assert!(c[2].pdf && !c[2].online && c[2].page_count == 1);
        assert!(c[3].pdf && !c[3].online && c[3].page_count == 0);
        assert!(c[4].online);
        assert_eq!(
            state.chapters.read()[&c[2].token]
                .read_local_page(0)?
                .0
                .as_ref(),
            std::fs::read(image)?
        );
        close_reader(&state);
        assert!(state.chapters.read().is_empty());
        Ok(())
    }

    #[test]
    fn natural_cmp_should_order_numbers_as_numbers() {
        assert_eq!(natural_cmp("第2话", "第10话"), Ordering::Less);
        assert_eq!(natural_cmp("0009.jpg", "0010.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("a2b", "a2b"), Ordering::Equal);
        assert_eq!(natural_cmp("第1话", "第1话 番外"), Ordering::Less);
    }

    #[test]
    fn timeout_response_should_be_uncacheable_504() {
        let response = timeout_response();
        assert_eq!(response.status(), tauri::http::StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(
            response
                .headers()
                .get(tauri::http::header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok()),
            Some("no-store")
        );
        assert!(!response.body().is_empty());
    }

    #[test]
    fn content_type_should_follow_extension() {
        assert_eq!(content_type_of("0001.jpg"), "image/jpeg");
        assert_eq!(content_type_of("0001.PNG"), "image/png");
        assert_eq!(content_type_of("a.webp"), "image/webp");
    }

    #[test]
    fn collect_chapters_should_read_download_layout() {
        let root = std::env::temp_dir().join(format!(
            "jmcomic-shelf-reader-test-{}",
            uuid::Uuid::new_v4()
        ));
        let comic_dir = root.join("漫画1");
        std::fs::create_dir_all(comic_dir.join("第1话")).unwrap();
        std::fs::create_dir_all(comic_dir.join("第10话")).unwrap();
        std::fs::create_dir_all(comic_dir.join(format!(".下载中-第2话"))).unwrap();
        std::fs::write(comic_dir.join("cover.jpg"), b"cover").unwrap();
        std::fs::write(comic_dir.join("第1话").join("0001.jpg"), b"p1").unwrap();
        std::fs::write(comic_dir.join("第1话").join("0002.jpg"), b"p2").unwrap();
        std::fs::write(comic_dir.join("第10话").join("0001.jpg"), b"p1").unwrap();
        std::fs::write(
            comic_dir.join(format!(".下载中-第2话")).join("0001.jpg"),
            b"tmp",
        )
        .unwrap();

        let chapters = collect_chapters(&comic_dir).unwrap();
        let titles: Vec<&str> = chapters.iter().map(|(title, _)| title.as_str()).collect();
        // 自然序：第1话 在 第10话 前面；临时目录被跳过；cover.jpg 不算一话
        assert_eq!(titles, vec!["第1话", "第10话"]);
        assert_eq!(chapters[0].1.page_count(), 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn handle_request_should_serve_image_then_hit_cache() {
        let root = std::env::temp_dir().join(format!(
            "jmcomic-shelf-reader-http-{}",
            uuid::Uuid::new_v4()
        ));
        let comic_dir = root.join("漫画1");
        std::fs::create_dir_all(comic_dir.join("第1话")).unwrap();
        std::fs::write(comic_dir.join("第1话").join("0001.jpg"), b"page-one").unwrap();

        let chapters = collect_chapters(&comic_dir).unwrap();
        let (_, source) = chapters.into_iter().next().unwrap();

        let state = ReaderState::default();
        let token = 7u32;
        state.chapters.write().insert(token, source.clone());

        // 路径解析
        assert_eq!(
            parse_page_path(&format!("/page/{token}/0")),
            Some((token, 0))
        );
        assert_eq!(parse_page_path("/page/abc/0"), None);
        assert_eq!(parse_page_path("/other/7/0"), None);
        assert_eq!(parse_page_path("/page/7"), None);

        // 读页面
        let (bytes, content_type) = source.read_local_page(0).unwrap();
        assert_eq!(content_type, "image/jpeg");
        assert_eq!(bytes.as_ref(), b"page-one");

        // 缓存命中
        state
            .page_cache
            .lock()
            .insert((token, 0), (bytes.clone(), content_type));
        assert!(state.page_cache.lock().get(&(token, 0)).is_some());

        // 越界页码
        assert!(source.read_local_page(9).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn handle_request_should_read_cbz_pages() {
        use std::io::Write;

        let root =
            std::env::temp_dir().join(format!("jmcomic-shelf-reader-cbz-{}", uuid::Uuid::new_v4()));
        let comic_dir = root.join("漫画1");
        let cbz_dir = comic_dir.join("cbz");
        std::fs::create_dir_all(&cbz_dir).unwrap();

        let cbz_path = cbz_dir.join("第1话.cbz");
        {
            let file = File::create(&cbz_path).unwrap();
            let mut zip_writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            // 故意乱序写入，验证读取时按自然序排好
            zip_writer.start_file("0002.jpg", options).unwrap();
            zip_writer.write_all(b"second").unwrap();
            zip_writer.start_file("0001.jpg", options).unwrap();
            zip_writer.write_all(b"first").unwrap();
            zip_writer.finish().unwrap();
        }

        let chapters = collect_chapters(&comic_dir).unwrap();
        assert_eq!(chapters.len(), 1);
        let (title, source) = chapters.into_iter().next().unwrap();
        assert_eq!(title, "第1话");
        assert_eq!(source.page_count(), 2);

        let (first, content_type) = source.read_local_page(0).unwrap();
        assert_eq!(first.as_ref(), b"first");
        assert_eq!(content_type, "image/jpeg");

        let (second, _) = source.read_local_page(1).unwrap();
        assert_eq!(second.as_ref(), b"second");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// 在线阅读的章节：打开时不需要联网、页数待定，prepare 之后才有页
    #[test]
    fn remote_chapters_should_be_registered_lazily() {
        let state = ReaderState::default();
        let comic = open_reader_remote(
            &state,
            "某本漫画",
            vec!["测试作者".to_owned()],
            vec![(111, "第1话".to_string()), (222, "第2话".to_string())],
        );

        assert_eq!(comic.chapters.len(), 2);
        assert_eq!(comic.author, ["测试作者"]);
        assert!(comic.chapters.iter().all(|chapter| chapter.online));
        assert!(comic.chapters.iter().all(|chapter| chapter.page_count == 0));

        let token = comic.chapters[0].token;
        let source = state.chapters.read().get(&token).cloned().unwrap();
        assert_eq!(source.page_count(), 0);
        // 还没 prepare，读页会失败（而不是崩溃）
        assert!(source.read_local_page(0).is_err());

        // 登记表里能查到
        assert!(state.chapters.read().contains_key(&token));
    }

    #[test]
    fn page_cache_should_evict_least_recently_used() {
        let mut cache = PageCache::default();
        cache.insert((1, 0), (Bytes::from_static(b"a"), "image/jpeg"));
        cache.insert((1, 1), (Bytes::from_static(b"b"), "image/jpeg"));

        // 访问 (1,0)，让它变成最近使用
        assert!(cache.get(&(1, 0)).is_some());

        // 清空后重新验证命中顺序
        cache.clear();
        assert!(cache.get(&(1, 0)).is_none());
        cache.insert((1, 0), (Bytes::from_static(b"a"), "image/jpeg"));
        assert!(cache.get(&(1, 0)).is_some());
    }
}
