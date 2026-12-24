use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    sync::{atomic::AtomicU32, Arc},
};

use eyre::{eyre, OptionExt, WrapErr};
use lopdf::{
    content::{Content, Operation},
    dictionary, Bookmark, Document, Object, Stream,
};
use parking_lot::Mutex;
use rayon::iter::{IntoParallelIterator, ParallelIterator};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;
use tracing::instrument;

use crate::{
    config::ExportSkipMode,
    events::ExportPdfEvent,
    export::{
        cbz_direct, chapter_export_path, get_image_paths, ComicExportLockGuard, ExportFormat,
    },
    extensions::AppHandleExt,
    types::{ChapterInfo, Comic},
};

struct PdfCreateErrorEventGuard {
    uuid: String,
    app: AppHandle,
    success: bool,
}

impl Drop for PdfCreateErrorEventGuard {
    fn drop(&mut self) {
        if self.success {
            return;
        }

        let uuid = self.uuid.clone();
        let _ = ExportPdfEvent::CreateError { uuid }.emit(&self.app);
    }
}

struct PdfMergeErrorEventGuard {
    uuid: String,
    app: AppHandle,
    success: bool,
}

impl Drop for PdfMergeErrorEventGuard {
    fn drop(&mut self) {
        if self.success {
            return;
        }

        let uuid = self.uuid.clone();
        let _ = ExportPdfEvent::MergeError { uuid }.emit(&self.app);
    }
}

pub(crate) struct PdfScratch(PathBuf);

impl PdfScratch {
    pub fn new(root: &Path) -> eyre::Result<Self> {
        let dir = root.join(format!(".pdf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir)?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PdfScratch {
    fn drop(&mut self) {
        if let Err(err) = std::fs::remove_dir_all(&self.0) {
            tracing::warn!("清理 PDF 临时目录失败: {err}");
        }
    }
}

pub(crate) struct PdfImages {
    pub paths: Vec<PathBuf>,
    // Only files created for this export belong to the guard.
    _scratch: Option<PdfScratch>,
}

pub(crate) fn chapter_images(
    app: &AppHandle,
    chapter: &ChapterInfo,
    task_id: &str,
) -> eyre::Result<PdfImages> {
    if let Some(dir) = chapter
        .chapter_download_dir
        .as_ref()
        .filter(|dir| chapter.is_downloaded == Some(true) && dir.is_dir())
    {
        let paths = get_image_paths(dir, false)?;
        if !paths.is_empty() {
            return Ok(PdfImages {
                paths,
                _scratch: None,
            });
        }
    }
    let cache = app.path().app_cache_dir()?;
    std::fs::create_dir_all(&cache)?;
    let scratch = PdfScratch::new(&cache)?;
    let format = crate::types::DownloadFormat::Jpeg;
    let paths = tauri::async_runtime::block_on(async {
        let jobs = cbz_direct::chapter_images(app, chapter, format).await?;
        let mut paths = Vec::with_capacity(jobs.len());
        let total = jobs.len() as u32;
        for (i, url, blocks, ext) in jobs {
            let bytes = cbz_direct::download_and_encode_img(app, &url, blocks, format).await?;
            let path = scratch.path().join(format!("{i:06}.{ext}"));
            std::fs::write(&path, bytes)?;
            paths.push(path);
            let _ = ExportPdfEvent::Images {
                uuid: task_id.to_owned(),
                current: paths.len() as u32,
                total,
            }
            .emit(app);
        }
        Ok::<_, eyre::Report>(paths)
    })?;
    Ok(PdfImages {
        paths,
        _scratch: Some(scratch),
    })
}

#[allow(clippy::cast_possible_truncation)]
#[allow(clippy::too_many_lines)]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, comic_title = comic.name))]
pub fn pdf(app: &AppHandle, comic: &Comic, task_id: String) -> eyre::Result<()> {
    let comic_id = comic.id;
    let comic_title = &comic.name;
    let export_lock = app.get_export_lock().inner().clone();

    // 检查导出锁
    if !export_lock.try_acquire(comic_id) {
        return Err(eyre!("漫画`{comic_title}`正在导出，请稍后再试"));
    }

    let _guard = ComicExportLockGuard {
        lock: export_lock.clone(),
        comic_id,
    };

    // 获取配置
    let (skip_mode, enable_merge) = {
        let config = app.get_config().inner().read();

        let skip_mode = config.export_skip_mode;
        let enable_merge = if skip_mode == ExportSkipMode::SkipExported {
            false
        } else {
            config.enable_merge_pdf
        };

        (skip_mode, enable_merge)
    };

    let selected_chapters = comic.chapter_infos.clone();
    // 调用内部实现
    pdf_internal(
        app,
        comic,
        task_id,
        selected_chapters,
        skip_mode,
        enable_merge,
    )
}

#[allow(clippy::cast_possible_truncation)]
#[allow(clippy::too_many_lines)]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, comic_title = comic.name))]
pub fn pdf_chapters(
    app: &AppHandle,
    comic: &Comic,
    chapter_ids: Vec<i64>,
    task_id: String,
) -> eyre::Result<()> {
    let comic_id = comic.id;
    let comic_title = &comic.name;
    let export_lock = app.get_export_lock().inner().clone();

    // 检查导出锁
    if !export_lock.try_acquire(comic_id) {
        return Err(eyre!("漫画`{comic_title}`正在导出，请稍后再试"));
    }

    let _guard = ComicExportLockGuard {
        lock: export_lock.clone(),
        comic_id,
    };
    let selected_chapters = comic
        .chapter_infos
        .iter()
        .filter(|c| chapter_ids.contains(&c.chapter_id))
        .cloned()
        .collect();
    pdf_internal(
        app,
        comic,
        task_id,
        selected_chapters,
        ExportSkipMode::None,
        false,
    )
}

#[allow(clippy::cast_possible_truncation)]
#[allow(clippy::too_many_lines)]
#[instrument(level = "error", skip_all, fields(skip_mode = ?skip_mode, enable_merge = enable_merge))]
fn pdf_internal(
    app: &AppHandle,
    comic: &Comic,
    create_event_uuid: String,
    selected_chapters: Vec<ChapterInfo>,
    skip_mode: ExportSkipMode,
    enable_merge: bool,
) -> eyre::Result<()> {
    if selected_chapters.is_empty() {
        return Err(eyre!("没有可导出的章节"));
    }
    // 发送开始创建pdf事件
    let _ = ExportPdfEvent::CreateStart {
        uuid: create_event_uuid.clone(),
        comic_title: comic.name.clone(),
        total: selected_chapters.len() as u32,
    }
    .emit(app);
    // 如果success为false，drop时发送CreateError事件
    let mut create_error_event_guard = PdfCreateErrorEventGuard {
        uuid: create_event_uuid.clone(),
        app: app.clone(),
        success: false,
    };
    // 用来记录创建pdf的进度
    let created_count = Arc::new(AtomicU32::new(0));

    let extension = ExportFormat::Pdf.extension();
    let comic_export_dir = comic.get_comic_export_dir(app)?;
    let pdf_export_dir = comic_export_dir.join(extension);
    std::fs::create_dir_all(&pdf_export_dir)?;
    comic.save_metadata_to_dir(&comic_export_dir)?;
    crate::local_index::invalidate();

    // 章节和它们对应的pdf路径(用于合并)
    let chapter_with_pdf_path = Arc::new(Mutex::new(Vec::new()));

    // 并发处理
    let current_span = tracing::Span::current();
    let create_pdf_concurrency = app.get_config().read().create_pdf_concurrency;
    let thread_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(create_pdf_concurrency)
        .build()
        .wrap_err("rayon线程池创建失败")?;

    thread_pool.install(|| {
        let selected_chapters = selected_chapters.into_par_iter();
        selected_chapters.try_for_each(|mut chapter_info| -> eyre::Result<()> {
            let _enter = current_span.enter();
            let span = tracing::error_span!(
                "export_pdf_rayon",
                comic_id = comic.id,
                comic_title = comic.name,
                chapter_id = chapter_info.chapter_id,
                chapter_title = chapter_info.chapter_title
            );
            let _enter = span.enter();

            // 创建pdf文件（顺带建好目录）
            let local = chapter_info.is_downloaded == Some(true)
                && chapter_info
                    .chapter_download_dir
                    .as_ref()
                    .is_some_and(|dir| dir.is_dir());
            let pdf_path = if local && comic.comic_download_dir.is_some() {
                chapter_export_path(comic, &chapter_info, &pdf_export_dir, extension)?.1
            } else {
                pdf_export_dir.join(format!(
                    "{}.pdf",
                    crate::utils::filename_filter(&chapter_info.chapter_title)
                ))
            };
            // 跳过逻辑
            let should_skip = match skip_mode {
                ExportSkipMode::SkipExported
                    if chapter_info.is_pdf_exported || pdf_path.exists() =>
                {
                    true
                }
                ExportSkipMode::SkipExisting if pdf_path.exists() => true,
                _ => false,
            };

            if should_skip {
                // 如果文件存在且需要合并，记录路径
                if enable_merge && pdf_path.exists() {
                    chapter_with_pdf_path
                        .lock()
                        .push((chapter_info.clone(), pdf_path));
                }
                // 更新进度
                let current = created_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let _ = ExportPdfEvent::CreateProgress {
                    uuid: create_event_uuid.clone(),
                    current,
                }
                .emit(app);
                return Ok(());
            }

            let images = chapter_images(app, &chapter_info, &create_event_uuid)?;
            create_pdf(images.paths, &pdf_path).wrap_err("创建pdf失败")?;
            chapter_info.is_pdf_exported = true;

            // 更新创建pdf的进度
            chapter_with_pdf_path.lock().push((chapter_info, pdf_path));
            // 发送创建pdf进度事件
            let current = created_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            let _ = ExportPdfEvent::CreateProgress {
                uuid: create_event_uuid.clone(),
                current,
            }
            .emit(app);

            Ok(())
        })
    })?;

    create_error_event_guard.success = true;

    // 发送创建pdf完成事件
    let _ = ExportPdfEvent::CreateEnd {
        uuid: create_event_uuid.clone(),
        comic_id: comic.id,
        chapter_export_dir: pdf_export_dir.clone(),
    }
    .emit(app);

    // 合并PDF
    if enable_merge {
        let chapter_and_pdf_path_pairs = std::mem::take(&mut *chapter_with_pdf_path.lock());
        merge_pdf_files(
            app,
            comic,
            create_event_uuid,
            &comic_export_dir,
            chapter_and_pdf_path_pairs,
        )?;
    }

    Ok(())
}

#[allow(clippy::cast_possible_truncation)]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, comic_title = comic.name))]
fn merge_pdf_files(
    app: &AppHandle,
    comic: &Comic,
    merge_event_uuid: String,
    comic_export_dir: &Path,
    mut chapter_and_pdf_path_pairs: Vec<(ChapterInfo, PathBuf)>,
) -> eyre::Result<()> {
    chapter_and_pdf_path_pairs.sort_by(|(a, _), (b, _)| a.order.cmp(&b.order));
    let chapter_pdf_paths: Vec<PathBuf> = chapter_and_pdf_path_pairs
        .into_iter()
        .map(|(_, pdf_path)| pdf_path)
        .collect();

    // 发送开始合并pdf事件
    let _ = ExportPdfEvent::MergeStart {
        uuid: merge_event_uuid.clone(),
        comic_title: comic.name.clone(),
        total: 1,
    }
    .emit(app);
    // 如果success为false，drop时发送MergeError事件
    let mut merge_error_event_guard = PdfMergeErrorEventGuard {
        uuid: merge_event_uuid.clone(),
        app: app.clone(),
        success: false,
    };

    let extension = ExportFormat::Pdf.extension();
    let comic_download_dir_name = comic
        .get_comic_download_dir_name()
        .unwrap_or_else(|_| crate::utils::filename_filter(&comic.name));
    let pdf_dir = comic_export_dir.join(extension);
    std::fs::create_dir_all(&pdf_dir).wrap_err(format!("创建目录`{}`失败", pdf_dir.display()))?;
    let save_path = pdf_dir.join(format!("{comic_download_dir_name}.{extension}"));

    // 合并pdf
    let chapter_files = chapter_pdf_paths.clone();
    merge_pdf_file(chapter_pdf_paths, &save_path).wrap_err("合并pdf失败")?;
    // 合并成功后删掉分章 pdf：只保留 pdf/{漫画名}.pdf 这一份
    for path in chapter_files {
        if path != save_path {
            let _ = std::fs::remove_file(&path);
        }
    }

    // 发送合并pdf进度事件
    let _ = ExportPdfEvent::MergeProgress {
        uuid: merge_event_uuid.clone(),
        current: 1,
    }
    .emit(app);
    merge_error_event_guard.success = true;
    // 发送合并pdf完成事件
    let _ = ExportPdfEvent::MergeEnd {
        uuid: merge_event_uuid,
        comic_id: comic.id,
        chapter_export_dir: save_path,
    }
    .emit(app);
    Ok(())
}

/// 用`image_paths`中的图片创建PDF文件，保存到`pdf_path`
#[allow(clippy::similar_names)]
#[allow(clippy::cast_possible_truncation)]
#[instrument(level = "error", skip_all, fields(pdf_path = %pdf_path.display()))]
pub(crate) fn create_pdf(image_paths: Vec<PathBuf>, pdf_path: &Path) -> eyre::Result<()> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = vec![];

    for image_path in image_paths {
        if !image_path.is_file() {
            continue;
        }

        let buffer = read_image_to_buffer(&image_path)
            .wrap_err(format!("将`{}`读取到buffer失败", image_path.display()))?;
        let (width, height) = image::image_dimensions(&image_path)
            .wrap_err(format!("获取`{}`的尺寸失败", image_path.display()))?;
        let image_stream = match lopdf::xobject::image_from(buffer) {
            Ok(stream) => stream,
            Err(_) => {
                let rgb = image::open(&image_path)
                    .wrap_err(format!("解码`{}`失败", image_path.display()))?
                    .to_rgb8();
                let mut jpeg = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
                    .encode_image(&rgb)
                    .wrap_err(format!("转码`{}`失败", image_path.display()))?;
                lopdf::xobject::image_from(jpeg)
                    .wrap_err(format!("创建`{}`的图片流失败", image_path.display()))?
            }
        };
        // 将图片流添加到doc中
        let img_id = doc.add_object(image_stream);
        // 图片的名称，用于 Do 操作在页面上显示图片
        let img_name = format!("X{}", img_id.0);
        // 用于设置图片在页面上的位置和大小
        let cm_operation = Operation::new(
            "cm",
            vec![
                width.into(),
                0.into(),
                0.into(),
                height.into(),
                0.into(),
                0.into(),
            ],
        );
        // 用于显示图片
        let do_operation = Operation::new("Do", vec![Object::Name(img_name.as_bytes().to_vec())]);
        // 创建页面，设置图片的位置和大小，然后显示图片
        // 因为是从零开始创建PDF，所以没必要用 q 和 Q 操作保存和恢复图形状态
        let content = Content {
            operations: vec![cm_operation, do_operation],
        };
        let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode()?));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
            "MediaBox" => vec![0.into(), 0.into(), width.into(), height.into()],
        });
        // 将图片以 XObject 的形式添加到文档中
        // Do 操作只能引用 XObject(所以前面定义的 Do 操作的参数是 img_name, 而不是 img_id)
        doc.add_xobject(page_id, img_name.as_bytes(), img_id)?;
        // 记录新创建的页面的 ID
        page_ids.push(page_id);
    }
    // 将"Pages"添加到doc中
    let pages_dict = dictionary! {
        "Type" => "Pages",
        "Count" => page_ids.len() as u32,
        "Kids" => page_ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages_dict));
    // 新建一个"Catalog"对象，将"Pages"对象添加到"Catalog"对象中，然后将"Catalog"对象添加到doc中
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    doc.compress();

    let tmp_path = pdf_path.with_extension("pdf.tmp");
    if let Err(err) = doc.save(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err).wrap_err(format!("保存`{}`失败", tmp_path.display()));
    }
    // Windows 上 rename 不覆盖已存在的目标
    if pdf_path.exists() {
        std::fs::remove_file(pdf_path)
            .wrap_err(format!("删除旧的pdf`{}`失败", pdf_path.display()))?;
    }
    std::fs::rename(&tmp_path, pdf_path).wrap_err(format!(
        "将`{}`重命名为`{}`失败",
        tmp_path.display(),
        pdf_path.display()
    ))?;

    Ok(())
}

/// 读取`image_path`中的图片数据到buffer中
#[instrument(level = "error", skip_all, fields(image_path = %image_path.display()))]
fn read_image_to_buffer(image_path: &Path) -> eyre::Result<Vec<u8>> {
    let file =
        std::fs::File::open(image_path).wrap_err(format!("打开`{}`失败", image_path.display()))?;
    let mut reader = std::io::BufReader::new(file);
    let mut buffer = vec![];
    reader
        .read_to_end(&mut buffer)
        .wrap_err(format!("读取`{}`失败", image_path.display()))?;
    Ok(buffer)
}

/// 将`chapter_pdf_paths`中的PDF按顺序合并成一个，保存到`pdf_path`中
#[allow(clippy::cast_possible_truncation)]
#[instrument(level = "error", skip_all, fields(pdf_path = %pdf_path.display()))]
fn merge_pdf_file(chapter_pdf_paths: Vec<PathBuf>, pdf_path: &Path) -> eyre::Result<()> {
    let mut doc = Document::with_version("1.5");
    let mut doc_page_ids = vec![];
    let mut doc_objects = BTreeMap::new();

    for chapter_pdf_path in chapter_pdf_paths {
        let mut chapter_doc = Document::load(&chapter_pdf_path)
            .wrap_err(format!("加载`{}`失败", chapter_pdf_path.display()))?;
        chapter_doc.renumber_objects_with(doc.max_id);
        doc.max_id = chapter_doc.max_id + 1;
        // 获取这个章节PDF中的所有页面，并给第一个页面添加书签
        let mut chapter_page_ids = vec![];
        for (page_num, object_id) in chapter_doc.get_pages() {
            // 第一个页面需要添加书签
            if page_num == 1 {
                let chapter_title = chapter_pdf_path
                    .file_stem()
                    .ok_or_eyre(format!("获取`{}`的文件名失败", chapter_pdf_path.display()))?
                    .to_string_lossy()
                    .to_string();
                let bookmark = Bookmark::new(chapter_title, [0.0, 0.0, 1.0], 0, object_id);
                doc.add_bookmark(bookmark, None);
            }
            chapter_page_ids.push(object_id);
        }

        doc_page_ids.extend(chapter_page_ids);
        doc_objects.extend(chapter_doc.objects);
    }
    // 在doc中新建一个"Pages"对象，将所有章节的页面添加到这个"Pages"对象中
    let pages_id = doc.add_object(dictionary! {
        "Type" => "Pages",
        "Count" => doc_page_ids.len() as u32,
        "Kids" => doc_page_ids.into_iter().map(Object::Reference).collect::<Vec<_>>(),
    });

    for (object_id, mut object) in doc_objects {
        match object.type_name().unwrap_or(b"") {
            b"Page" => {
                if let Ok(page_dict) = object.as_dict_mut() {
                    page_dict.set("Parent", pages_id);
                    doc.objects.insert(object_id, object);
                };
            }
            // 忽略这些对象
            b"Catalog" | b"Pages" | b"Outlines" | b"Outline" => {}
            // 将所有其他对象添加到doc中
            _ => {
                doc.objects.insert(object_id, object);
            }
        }
    }
    // 新建一个"Catalog"对象，将"Pages"对象添加到"Catalog"对象中，然后将"Catalog"对象添加到doc中
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    // 如果有书签没有关联到具体页面，将这些书签指向第一个页面
    doc.adjust_zero_pages();
    // 将书签添加到doc中
    if let Some(outline_id) = doc.build_outline() {
        if let Ok(Object::Dictionary(catalog_dict)) = doc.get_object_mut(catalog_id) {
            catalog_dict.set("Outlines", Object::Reference(outline_id));
        }
    }
    // 重新编号doc的对象
    doc.renumber_objects();

    doc.compress();

    let tmp_path = pdf_path.with_extension("pdf.tmp");
    if let Err(err) = doc.save(&tmp_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err).wrap_err(format!("保存`{}`失败", tmp_path.display()));
    }
    // Windows 上 rename 不覆盖已存在的目标
    if pdf_path.exists() {
        std::fs::remove_file(pdf_path)
            .wrap_err(format!("删除旧的pdf`{}`失败", pdf_path.display()))?;
    }
    std::fs::rename(&tmp_path, pdf_path).wrap_err(format!(
        "将`{}`重命名为`{}`失败",
        tmp_path.display(),
        pdf_path.display()
    ))?;
    Ok(())
}

#[cfg(test)]
mod scratch_tests {
    use super::*;
    #[test]
    fn pdf_scratch_is_private_and_cleans_on_error() -> eyre::Result<()> {
        let root = PdfScratch::new(&std::env::temp_dir())?;
        let existing = root.path().join("existing.jpg");
        std::fs::write(&existing, b"original")?;
        let first = PdfScratch::new(root.path())?;
        let second = PdfScratch::new(root.path())?;
        let path = first.path().to_owned();
        std::fs::write(path.join("page.jpg"), b"temp")?;
        drop(first);
        assert!(!path.exists());
        assert!(second.path().is_dir());
        assert_eq!(std::fs::read(existing)?, b"original");
        Ok(())
    }
}
