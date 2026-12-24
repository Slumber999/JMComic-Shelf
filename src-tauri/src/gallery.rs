//! 本地画廊：页级收藏，图片存应用数据目录，索引一份 JSON。
//! 预留 gallery_id：当前只有 default，后续加多画廊时不需要改文件结构。

use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose, Engine as _};
use bytes::Bytes;
use eyre::{eyre, WrapErr};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
use tracing::instrument;
use uuid::Uuid;

use crate::{
    errors::{CommandError, CommandResult},
    reader::read_page_bytes,
};

const DEFAULT_GALLERY: &str = "default";
const INDEX_VERSION: u32 = 1;

#[derive(Default, Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryItem {
    pub id: String,
    pub gallery_id: String,
    pub comic_id: i64,
    pub comic_title: String,
    pub chapter_id: i64,
    pub chapter_title: String,
    pub page_index: i64,
    pub width: u32,
    pub height: u32,
    pub created_at: i64,
    /// 图片内容最后修改时间；前端用它做缓存失效
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GalleryIndex {
    version: u32,
    items: Vec<GalleryItem>,
}

impl Default for GalleryIndex {
    fn default() -> Self {
        Self {
            version: INDEX_VERSION,
            items: Vec::new(),
        }
    }
}

static GALLERY_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
}

fn gallery_dir(app: &AppHandle) -> eyre::Result<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .wrap_err("获取应用数据目录失败")?
        .join("gallery");
    fs::create_dir_all(dir.join("images")).wrap_err("创建画廊图片目录失败")?;
    Ok(dir)
}

fn index_path(app: &AppHandle) -> eyre::Result<PathBuf> {
    Ok(gallery_dir(app)?.join("index.json"))
}

fn load_index(app: &AppHandle) -> eyre::Result<GalleryIndex> {
    let mut index: GalleryIndex = crate::utils::read_json_or_default(&index_path(app)?)?;
    index.version = INDEX_VERSION;
    Ok(index)
}

fn save_index(app: &AppHandle, index: &GalleryIndex) -> eyre::Result<()> {
    let path = index_path(app)?;
    let text = serde_json::to_string_pretty(index).wrap_err("序列化画廊索引失败")?;
    crate::utils::write_file_atomic(&path, &text).wrap_err("写入画廊索引失败")
}

// 文件名必须完整匹配，避免误删前缀相同的图片或读到临时文件。
fn find_image(dir: &Path, id: &str) -> eyre::Result<Option<PathBuf>> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.file_stem().and_then(|s| s.to_str()) == Some(id) && path.is_file() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

// 在画廊锁内执行。索引提交前保留原件，失败时还原；暂存文件不进入 images 目录。
fn change_image(
    path: &Path,
    replacement: Option<&[u8]>,
    commit: impl FnOnce() -> eyre::Result<()>,
) -> eyre::Result<()> {
    let dir = path.parent().and_then(Path::parent).ok_or_else(|| eyre!("画廊路径无效"))?;
    let backup = dir.join(format!("{}.bak", Uuid::new_v4()));
    let temp = backup.with_extension("tmp");
    if let Some(bytes) = replacement {
        if let Err(err) = fs::write(&temp, bytes) {
            let _ = fs::remove_file(&temp);
            return Err(err.into());
        }
    }
    if let Err(err) = fs::rename(path, &backup) {
        let _ = fs::remove_file(&temp);
        return Err(err.into());
    }
    let result = (|| {
        if replacement.is_some() {
            fs::rename(&temp, path)?;
        }
        commit()
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&temp);
        fs::rename(&backup, path)
            .wrap_err_with(|| format!("操作失败（{err}），原图保留于 {}", backup.display()))?;
        return Err(err);
    }
    if let Err(err) = fs::remove_file(&backup) {
        tracing::warn!(%err, path = %backup.display(), "清理画廊暂存文件失败");
    }
    Ok(())
}

fn extension_of(content_type: &str) -> &'static str {
    match content_type {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "jpg",
    }
}

fn content_type_of(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/jpeg",
    }
}


#[instrument(level = "error", skip_all, fields(comic_id = comic_id, page = page_index))]
fn add_image(
    app: &AppHandle,
    bytes: Bytes,
    content_type: &str,
    comic_id: i64,
    comic_title: String,
    chapter_id: i64,
    chapter_title: String,
    page_index: i64,
) -> eyre::Result<GalleryItem> {
    let _guard = GALLERY_LOCK.lock();
    let mut index = load_index(app)?;
    // 同页重复保存时替换并置顶
    let existing_index = index.items.iter().position(|item| {
        item.gallery_id == DEFAULT_GALLERY
            && item.comic_id == comic_id
            && item.chapter_id == chapter_id
            && item.page_index == page_index
    });
    let id = existing_index
        .map(|position| index.items[position].id.clone())
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    let dir = gallery_dir(app)?;
    let ext = extension_of(content_type);
    let name = format!("{id}.{ext}");
    let image_path = dir.join("images").join(&name);
    fs::write(&image_path, &bytes).wrap_err("写入画廊图片失败")?;
    // 清理同 id 的旧文件
    if let Ok(entries) = fs::read_dir(dir.join("images")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != image_path
                && path.file_stem().and_then(|s| s.to_str()) == Some(id.as_str())
            {
                let _ = fs::remove_file(path);
            }
        }
    }
    let (width, height) = image::image_dimensions(&image_path)
        .wrap_err("读取画廊图片尺寸失败")?;
    let created_at = now_ms().max(
        index
            .items
            .iter()
            .map(|item| item.created_at)
            .max()
            .unwrap_or(0)
            + 1,
    );
    let item = GalleryItem {
        id,
        gallery_id: DEFAULT_GALLERY.to_string(),
        comic_id,
        comic_title,
        chapter_id,
        chapter_title,
        page_index,
        width,
        height,
        created_at,
        updated_at: now_ms(),
    };
    if let Some(position) = existing_index {
        index.items[position] = item.clone();
    } else {
        index.items.push(item.clone());
    }
    index.items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    save_index(app, &index)?;
    Ok(item)
}

#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all)]
pub fn gallery_list(app: AppHandle) -> CommandResult<Vec<GalleryItem>> {
    let _guard = GALLERY_LOCK.lock();
    load_index(&app)
        .map(|index| index.items)
        .map_err(|err| CommandError::from("读取画廊失败", err))
}

#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(token = token, index = index))]
pub async fn gallery_add_page(
    app: AppHandle,
    token: u32,
    index: usize,
    comic_id: i64,
    comic_title: String,
    chapter_id: i64,
    chapter_title: String,
    page_index: i64,
) -> CommandResult<GalleryItem> {
    let (bytes, content_type) = read_page_bytes(&app, token, index)
        .await
        .map_err(|err| CommandError::from("读取当前页失败", err))?;
    let app_for_task = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        add_image(
            &app_for_task,
            bytes,
            content_type,
            comic_id,
            comic_title,
            chapter_id,
            chapter_title,
            page_index,
        )
    })
    .await
    .map_err(|err| CommandError::from("收藏到画廊失败", eyre!("转码任务异常: {err}")))?
    .map_err(|err| CommandError::from("收藏到画廊失败", err))
}

#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(id = id))]
pub fn gallery_remove(app: AppHandle, id: String) -> CommandResult<()> {
    let _guard = GALLERY_LOCK.lock();
    let mut index = load_index(&app).map_err(|err| CommandError::from("读取画廊失败", err))?;
    let Some(item) = index.items.iter().find(|item| item.id == id).cloned() else {
        return Ok(());
    };
    let dir = gallery_dir(&app).map_err(|err| CommandError::from("删除画廊记录失败", err))?;
    let path = find_image(&dir.join("images"), &item.id)
        .map_err(|err| CommandError::from("删除画廊记录失败", err))?;
    index.items.retain(|item| item.id != id);
    let save = || save_index(&app, &index);
    match path {
        Some(path) => change_image(&path, None, save),
        None => save(),
    }
    .map_err(|err| CommandError::from("删除画廊记录失败", err))
}

/// 前端 canvas 还原后的 PNG 直接入画廊
#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(token = token, index = index))]
pub async fn gallery_add_page_png(
    app: AppHandle,
    token: u32,
    index: usize,
    comic_id: i64,
    comic_title: String,
    chapter_id: i64,
    chapter_title: String,
    page_index: i64,
    png: String,
) -> CommandResult<GalleryItem> {
    let _ = (token, index);
    let app_for_task = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = general_purpose::STANDARD
            .decode(png)
            .map_err(|err| CommandError::from("收藏到画廊失败", eyre!("PNG 数据无效：{err}")))?;
        // 仅读取 PNG 尺寸
        let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|err| CommandError::from("收藏到画廊失败", eyre!("PNG 读取失败：{err}")))?
            .into_dimensions()
            .map_err(|err| CommandError::from("收藏到画廊失败", eyre!("PNG 尺寸读取失败：{err}")))?;
        if width == 0 || height == 0 {
            return Err(CommandError::from("收藏到画廊失败", eyre!("PNG 尺寸异常")));
        }
        add_image(
            &app_for_task,
            Bytes::from(bytes),
            "image/png",
            comic_id,
            comic_title,
            chapter_id,
            chapter_title,
            page_index,
        )
        .map_err(|err| CommandError::from("收藏到画廊失败", err))
    })
    .await
    .map_err(|err| CommandError::from("收藏到画廊失败", eyre!("写入任务异常: {err}")))?
}
/// 画廊占用：整个 gallery 目录字节数，页数只数 images 下的原图
pub fn stats(app: &AppHandle) -> eyre::Result<(u64, u32)> {
    let dir = gallery_dir(app)?;
    let mut bytes = 0_u64;
    let mut pages = 0_u32;
    for entry in walkdir::WalkDir::new(&dir).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        bytes += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        if entry.path().parent().and_then(|parent| parent.file_name()).is_some_and(|name| name == "images") {
            pages += 1;
        }
    }
    Ok((bytes, pages))
}

/// 导出为 zip：index.json + images/ + thumbs/
pub fn zip_archive(app: &AppHandle) -> eyre::Result<Vec<u8>> {
    let dir = gallery_dir(app)?;
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for entry in walkdir::WalkDir::new(&dir).into_iter().filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = entry.path().strip_prefix(&dir)?;
            if relative.starts_with("thumbs") {
                continue;
            }
            writer.start_file(relative.to_string_lossy().to_string(), options)?;
            writer.write_all(&fs::read(entry.path())?)?;
        }
        writer.finish()?;
    }
    Ok(buffer.into_inner())
}



#[derive(Debug, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryImportFile {
    pub path: String,
    pub data: String,
}

#[derive(Debug, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GalleryImportResult {
    pub imported: u32,
    pub skipped: u32,
}

fn clean_import_path(path: &str) -> String {
    path.replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_string()
}

/// 校验并合并画廊条目；任何一条索引或图片不合法都整批拒绝
fn import_entries(app: &AppHandle, mut entries: Vec<(String, Vec<u8>)>) -> eyre::Result<GalleryImportResult> {
    if entries.is_empty() {
        return Err(eyre!("压缩包 / 文件夹是空的"));
    }
    for (path, _) in &mut entries {
        *path = clean_import_path(path);
    }
    let index_pos = entries
        .iter()
        .position(|(path, _)| path == "index.json" || path.ends_with("/index.json"))
        .ok_or_else(|| eyre!("缺少 index.json，不是画廊备份"))?;
    let index_path = entries[index_pos].0.clone();
    let prefix = index_path.trim_end_matches("index.json").to_string();
    if !prefix.is_empty() {
        for (path, _) in &mut entries {
            let stripped = path
                .strip_prefix(&prefix)
                .ok_or_else(|| eyre!("备份文件层级不一致"))?;
            *path = stripped.to_string();
        }
    }
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    for (path, data) in entries {
        if files.insert(path.clone(), data).is_some() {
            return Err(eyre!("备份里有重复文件：{path}"));
        }
    }
    let index_bytes = files
        .remove("index.json")
        .ok_or_else(|| eyre!("缺少 index.json"))?;
    let index: GalleryIndex =
        serde_json::from_slice(&index_bytes).wrap_err("index.json 格式不正确")?;
    if index.version != INDEX_VERSION {
        return Err(eyre!("不支持的画廊备份版本：{}", index.version));
    }
    let mut items = Vec::new();
    for item in index.items {
        if item.id.is_empty()
            || !item.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return Err(eyre!("画廊条目 id 不合法"));
        }
        if item.gallery_id != DEFAULT_GALLERY {
            return Err(eyre!("不支持的画廊分组：{}", item.gallery_id));
        }
        let image_name = files
            .keys()
            .find(|name| {
                name.strip_prefix("images/")
                    .is_some_and(|file| file.starts_with(&format!("{}.", item.id)))
            })
            .cloned()
            .ok_or_else(|| eyre!("条目 {} 缺少图片", item.id))?;
        let image = image::load_from_memory(
            files.get(&image_name).ok_or_else(|| eyre!("图片读取失败"))?,
        )
        .wrap_err_with(|| format!("条目 {} 的图片无法解码", item.id))?;
        if image.width() == 0 || image.height() == 0 {
            return Err(eyre!("条目 {} 的图片尺寸异常", item.id));
        }
        if item.width != image.width() || item.height != image.height() {
            return Err(eyre!(
                "条目 {} 的图片尺寸与索引不一致（索引 {}x{}，图片 {}x{}）",
                item.id,
                item.width,
                item.height,
                image.width(),
                image.height()
            ));
        }
        items.push((item, image_name));
    }

    let _guard = GALLERY_LOCK.lock();
    let mut current = load_index(app)?;
    let mut imported = 0_u32;
    let mut skipped = 0_u32;
    let dir = gallery_dir(app)?;
    for (item, image_name) in items {
        let duplicate = current.items.iter().any(|existing| {
            existing.id == item.id
                || (existing.gallery_id == item.gallery_id
                    && existing.comic_id == item.comic_id
                    && existing.chapter_id == item.chapter_id
                    && existing.page_index == item.page_index)
        });
        if duplicate {
            skipped += 1;
            continue;
        }
        let file_name = image_name
            .strip_prefix("images/")
            .ok_or_else(|| eyre!("图片路径不合法"))?;
        if file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
            return Err(eyre!("图片文件名不合法"));
        }
        let data = files.get(&image_name).ok_or_else(|| eyre!("图片读取失败"))?;
        fs::write(dir.join("images").join(file_name), data).wrap_err("写入导入图片失败")?;
        current.items.push(item);
        imported += 1;
    }
    current.items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    save_index(app, &current)?;
    Ok(GalleryImportResult { imported, skipped })
}

fn import_zip_bytes(app: &AppHandle, bytes: Vec<u8>) -> CommandResult<GalleryImportResult> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|err| CommandError::from("导入画廊失败", eyre!("ZIP 格式错误：{err}")))?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|err| CommandError::from("导入画廊失败", err))?;
        if file.is_dir() {
            continue;
        }
        let mut data = Vec::new();
        file.read_to_end(&mut data)
            .map_err(|err| CommandError::from("导入画廊失败", err))?;
        entries.push((file.name().to_string(), data));
    }
    import_entries(app, entries).map_err(|err| CommandError::from("导入画廊失败", err))
}

#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all)]
pub fn gallery_import_zip(app: AppHandle, data: String) -> CommandResult<GalleryImportResult> {
    let bytes = general_purpose::STANDARD
        .decode(data)
        .map_err(|err| CommandError::from("导入画廊失败", eyre!("ZIP 数据无效：{err}")))?;
    import_zip_bytes(&app, bytes)
}

/// 原生文件选择器把 ZIP 复制到 cache 后，按路径导入
#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(path = path))]
pub fn gallery_import_zip_path(app: AppHandle, path: String) -> CommandResult<GalleryImportResult> {
    let file = PathBuf::from(&path);
    let bytes = fs::read(&file)
        .map_err(|err| CommandError::from("导入画廊失败", eyre!("ZIP 文件不可读取：{err}")))?;
    let result = import_zip_bytes(&app, bytes);
    if let Ok(cache) = app.path().app_cache_dir() {
        if file.parent() == Some(cache.as_path())
            && file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("gallery-import"))
        {
            let _ = fs::remove_file(&file);
        }
    }
    result
}


#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(path = path))]
pub fn gallery_import_path(app: AppHandle, path: String) -> CommandResult<GalleryImportResult> {
    let root = PathBuf::from(&path);
    if !root.is_dir() {
        return Err(CommandError::from("导入画廊失败", eyre!("所选文件夹不可读取")));
    }
    let mut entries = Vec::new();
    for entry in walkdir::WalkDir::new(&root).into_iter().filter_map(Result::ok) {
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(&root)
            .map_err(|err| CommandError::from("导入画廊失败", err))?
            .to_string_lossy()
            .to_string();
        let data = fs::read(entry.path()).map_err(|err| CommandError::from("导入画廊失败", err))?;
        entries.push((relative, data));
    }
    let result = import_entries(&app, entries).map_err(|err| CommandError::from("导入画廊失败", err));
    // 只清理 Native 复制到 cache 的临时目录，不碰用户原始文件夹
    if let Ok(cache) = app.path().app_cache_dir() {
        let temp = cache.join("gallery-import");
        if root.starts_with(&temp) {
            let _ = fs::remove_dir_all(&root);
        }
    }
    result
}
#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all)]
pub fn gallery_import_folder(app: AppHandle, files: Vec<GalleryImportFile>) -> CommandResult<GalleryImportResult> {
    let mut entries = Vec::with_capacity(files.len());
    for file in files {
        let data = general_purpose::STANDARD
            .decode(file.data)
            .map_err(|err| CommandError::from("导入画廊失败", eyre!("文件数据无效：{err}")))?;
        entries.push((file.path, data));
    }
    import_entries(&app, entries).map_err(|err| CommandError::from("导入画廊失败", err))
}
/// 裁剪画廊原图：坐标基于原图像素，成功后直接替换文件并更新宽高
#[tauri::command]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(id = id))]
pub fn gallery_crop(app: AppHandle, id: String, x: u32, y: u32, width: u32, height: u32) -> CommandResult<GalleryItem> {
    let _guard = GALLERY_LOCK.lock();
    let dir = gallery_dir(&app).map_err(|err| CommandError::from("裁剪画廊图片失败", err))?;
    let mut index = load_index(&app).map_err(|err| CommandError::from("读取画廊索引失败", err))?;
    let item_index = index
        .items
        .iter()
        .position(|item| item.id == id)
        .ok_or_else(|| CommandError::from("裁剪画廊图片失败", eyre!("画廊记录不存在")))?;
    let image_path = find_image(&dir.join("images"), &id)
        .map_err(|err| CommandError::from("裁剪画廊图片失败", err))?
        .ok_or_else(|| CommandError::from("裁剪画廊图片失败", eyre!("原图不存在")))?;
    let ext = image_path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("jpg")
        .to_ascii_lowercase();
    let bytes = fs::read(&image_path).map_err(|err| CommandError::from("读取画廊图片失败", err))?;
    let image = image::load_from_memory(&bytes).map_err(|err| CommandError::from("解码画廊图片失败", err))?;
    if width < 16 || height < 16 || width > image.width().saturating_sub(x)
        || height > image.height().saturating_sub(y) {
        return Err(CommandError::from("裁剪画廊图片失败", eyre!("裁剪区域不合法")));
    }
    let cropped = image.crop_imm(x, y, width, height);
    let encoded = encode_cropped(&cropped, &ext)?;
    let item = &mut index.items[item_index];
    item.width = width;
    item.height = height;
    item.updated_at = now_ms();
    let updated = item.clone();
    change_image(&image_path, Some(&encoded), || save_index(&app, &index))
        .map_err(|err| CommandError::from("裁剪画廊图片失败", err))?;
    Ok(updated)
}

fn encode_cropped(image: &image::DynamicImage, ext: &str) -> CommandResult<Vec<u8>> {
    let mut buffer = Vec::new();
    match ext {
        "jpg" | "jpeg" => {
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buffer, 92);
            encoder
                .encode_image(image)
                .map_err(|err| CommandError::from("裁剪画廊图片失败", err))?;
        }
        "png" => {
            image
                .write_to(&mut Cursor::new(&mut buffer), image::ImageFormat::Png)
                .map_err(|err| CommandError::from("裁剪画廊图片失败", err))?;
        }
        "webp" => {
            image
                .write_to(&mut Cursor::new(&mut buffer), image::ImageFormat::WebP)
                .map_err(|err| CommandError::from("裁剪画廊图片失败", err))?;
        }
        _ => return Err(CommandError::from("裁剪画廊图片失败", eyre!("暂不支持裁剪这种格式"))),
    }
    Ok(buffer)
}
/// 自定义协议：/gallery/{id} 原图
pub fn handle_request(app: &AppHandle, path: &str) -> Option<tauri::http::Response<Vec<u8>>> {
    let Some(id) = path.strip_prefix("/gallery/") else {
        return None;
    };
    if id.is_empty() || !id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-') {
        return Some(crate::reader::not_found("bad gallery id"));
    }

    let _guard = GALLERY_LOCK.lock();
    let index = load_index(app).ok()?;
    let item = index.items.iter().find(|item| item.id == id)?.clone();
    let dir = gallery_dir(app).ok()?;
    let file = find_image(&dir.join("images"), &item.id).ok()??;
    let content_type = content_type_of(file.file_name()?.to_str()?);
    let bytes = fs::read(file).ok()?;
    Some(crate::reader::image_response(bytes, content_type))
}

#[cfg(test)]
mod gallery_tests {
    use super::*;

    #[test]
    fn image_changes_restore_original_on_index_failure() {
        let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let images = dir.join("images");
        fs::create_dir_all(&images).unwrap();
        let path = images.join("sample.png");
        fs::write(&path, b"original").unwrap();
        assert!(find_image(&images, "sam").unwrap().is_none());
        for replacement in [Some(&b"cropped"[..]), None] {
            let result = change_image(&path, replacement, || Err(eyre!("index failure")));
            assert!(result.is_err());
            assert_eq!(fs::read(&path).unwrap(), b"original");
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        }
        change_image(&path, Some(b"new"), || Ok(())).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        change_image(&path, None, || Ok(())).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
