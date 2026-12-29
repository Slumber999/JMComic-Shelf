use super::PdfWriter;
#[cfg(test)]
use eyre::OptionExt;
use eyre::{eyre, WrapErr};
#[cfg(test)]
use lopdf::{
    content::{Content, Operation},
    dictionary, Bookmark, Document, Object, Stream,
};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::{collections::BTreeMap, io::Read};
use tauri::AppHandle;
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

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, LazyLock,
};
static RUNNING: LazyLock<parking_lot::Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(Default::default);

pub(crate) struct PdfRun(String, Arc<AtomicBool>);
impl PdfRun {
    pub fn start(id: &str) -> eyre::Result<Self> {
        let mut map = RUNNING.lock();
        eyre::ensure!(!map.contains_key(id), "PDF 任务已经在运行");
        let flag = Arc::new(AtomicBool::new(false));
        map.insert(id.into(), flag.clone());
        Ok(Self(id.into(), flag))
    }
    pub fn check(&self) -> eyre::Result<()> {
        eyre::ensure!(!self.1.load(Ordering::Acquire), "PDF 导出已中止");
        Ok(())
    }
}
impl Drop for PdfRun {
    fn drop(&mut self) {
        RUNNING.lock().remove(&self.0);
    }
}
pub(crate) fn interrupt_pdf(id: &str) -> bool {
    if let Some(flag) = RUNNING.lock().get(id) {
        flag.store(true, Ordering::Release);
        true
    } else {
        false
    }
}

pub(crate) fn append_chapter(
    app: &AppHandle,
    writer: &mut PdfWriter,
    chapter: &ChapterInfo,
    run: &PdfRun,
    archive: Option<&crate::reader::Resources>,
) -> eyre::Result<()> {
    let task_id = &run.0;
    let check = || run.check();
    check()?;
    writer.chapter(chapter.chapter_id, &chapter.chapter_title)?;
    let mut page = |bytes: Vec<u8>, current: usize, total: usize| -> eyre::Result<()> {
        check()?;
        writer
            .page(bytes)
            .wrap_err_with(|| format!("{} 第 {current} 页写入失败", chapter.chapter_title))?;
        let _ = ExportPdfEvent::Images {
            uuid: task_id.to_owned(),
            current: current as u32,
            total: total as u32,
        }
        .emit(app);
        check()
    };
    if let Some(dir) = chapter
        .chapter_download_dir
        .as_ref()
        .filter(|dir| chapter.is_downloaded == Some(true) && dir.is_dir())
    {
        let paths = get_image_paths(dir, false)?;
        if !paths.is_empty() {
            for (i, path) in paths.iter().enumerate() {
                page(std::fs::read(path)?, i + 1, paths.len())?;
            }
            return Ok(());
        }
    }
    if let Some(resource) = archive {
        if let Some(total) = resource.archive_pages() {
            eyre::ensure!(total > 0, "本地文件损坏，无法导出");
            for i in 0..total {
                page(resource.archive_page(i)?, i + 1, total)?;
            }
            return Ok(());
        }
    }
    let format = crate::types::DownloadFormat::Jpeg;
    let jobs = tauri::async_runtime::block_on(cbz_direct::chapter_images(app, chapter, format))?;
    let total = jobs.len();
    eyre::ensure!(total > 0, "章节没有图片");
    for (i, (_, url, blocks, _)) in jobs.into_iter().enumerate() {
        check()?;
        let bytes = tauri::async_runtime::block_on(cbz_direct::download_and_encode_img(
            app, &url, blocks, format,
        ))?;
        page(bytes, i + 1, total)?;
    }
    Ok(())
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
    let extension = ExportFormat::Pdf.extension();
    let root = comic.get_comic_export_dir(app)?;
    let dir = root.join(extension);
    std::fs::create_dir_all(&dir)?;
    let name = comic
        .get_comic_download_dir_name()
        .unwrap_or_else(|_| crate::utils::filename_filter(&comic.name));
    let target = dir.join(format!("{name}.pdf"));
    let mut chapters = selected_chapters;
    chapters.sort_by_key(|c| c.order);
    let uuid = create_event_uuid;
    let run = PdfRun::start(&uuid)?;
    let archives: std::collections::HashMap<_, _> = comic
        .chapter_infos
        .iter()
        .map(|c| c.chapter_id)
        .zip(crate::reader::export_resources(&comic.chapter_infos, &root))
        .collect();
    let mut name_counts = std::collections::HashMap::new();
    for info in &comic.chapter_infos {
        *name_counts
            .entry(crate::utils::filename_filter(&info.chapter_title))
            .or_insert(0usize) += 1;
    }
    let mut outputs = std::collections::HashSet::new();
    let mut merged = if enable_merge {
        Some(PdfWriter::new(&target)?)
    } else {
        None
    };
    if !enable_merge {
        let _ = ExportPdfEvent::SplitPlan {
            uuid: uuid.clone(),
            chapter_ids: chapters.iter().map(|c| c.chapter_id).collect(),
        }
        .emit(app);
    }
    let mut saved = false;
    for (index, chapter) in chapters.iter().enumerate() {
        let local = chapter.is_downloaded == Some(true)
            && chapter
                .chapter_download_dir
                .as_ref()
                .is_some_and(|dir| dir.is_dir());
        run.check()?;
        let mut path = if local && comic.comic_download_dir.is_some() {
            chapter_export_path(comic, chapter, &dir, extension)?.1
        } else {
            dir.join(format!(
                "{}.pdf",
                crate::utils::filename_filter(&chapter.chapter_title)
            ))
        };
        if !enable_merge
            && name_counts
                .get(&crate::utils::filename_filter(&chapter.chapter_title))
                .is_some_and(|n| *n > 1)
        {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            path = path.with_file_name(format!("{stem} ({}).pdf", chapter.chapter_id));
        }
        eyre::ensure!(
            enable_merge || outputs.insert(path.clone()),
            "章节导出文件名冲突"
        );
        let skip = match skip_mode {
            ExportSkipMode::SkipExported => chapter.is_pdf_exported || path.is_file(),
            ExportSkipMode::SkipExisting => path.is_file(),
            _ => false,
        };
        if let Some(writer) = merged.as_mut() {
            append_chapter(
                app,
                writer,
                chapter,
                &run,
                archives.get(&chapter.chapter_id),
            )?;
        } else if !skip {
            let mut writer = PdfWriter::new(&path)?;
            append_chapter(
                app,
                &mut writer,
                chapter,
                &run,
                archives.get(&chapter.chapter_id),
            )?;
            run.check()?;
            writer.finish()?;
            if !saved {
                comic.save_metadata_to_dir(&root)?;
                saved = true;
            }
        }
        let _ = ExportPdfEvent::CreateProgress {
            uuid: uuid.clone(),
            current: (index + 1) as u32,
        }
        .emit(app);
    }
    create_error_event_guard.success = true;
    let _ = ExportPdfEvent::CreateEnd {
        uuid: uuid.clone(),
        comic_id: comic.id,
        chapter_export_dir: dir,
    }
    .emit(app);
    if let Some(writer) = merged {
        let _ = ExportPdfEvent::MergeStart {
            uuid: uuid.clone(),
            comic_title: comic.name.clone(),
            total: 1,
        }
        .emit(app);
        let mut guard = PdfMergeErrorEventGuard {
            uuid: uuid.clone(),
            app: app.clone(),
            success: false,
        };
        run.check()?;
        writer.finish()?;
        comic.save_metadata_to_dir(&root)?;

        let _ = ExportPdfEvent::MergeProgress {
            uuid: uuid.clone(),
            current: 1,
        }
        .emit(app);
        guard.success = true;
        let _ = ExportPdfEvent::MergeEnd {
            uuid,
            comic_id: comic.id,
            chapter_export_dir: target,
        }
        .emit(app);
    }
    Ok(())
}

// 旧版生成器仅用于生成兼容性测试样本。
#[cfg(test)]
/// 用`image_paths`中的图片创建PDF文件，保存到`pdf_path`
#[allow(clippy::similar_names)]
#[allow(clippy::cast_possible_truncation)]
#[instrument(level = "error", skip_all, fields(pdf_path = %pdf_path.display()))]
pub(crate) fn create_pdf(
    image_paths: Vec<PathBuf>,
    pdf_path: &Path,
    starts: &[(usize, i64)],
) -> eyre::Result<()> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut page_ids = vec![];

    let mut markers = starts.iter().copied().peekable();
    for image_path in image_paths {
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
        // 章节首张写入稳定 ID。合并时页面字典会保留，旧阅读器可忽略此扩展。
        if let Some((_, id)) = markers.next_if(|(start, _)| *start == page_ids.len()) {
            doc.get_object_mut(page_id)?
                .as_dict_mut()?
                .set("JMChapterID", id);
        }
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
    super::publish_export(&tmp_path, pdf_path)
}

/// 读取`image_path`中的图片数据到buffer中
#[instrument(level = "error", skip_all, fields(image_path = %image_path.display()))]
#[cfg(test)]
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
#[cfg(test)]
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
    super::publish_export(&tmp_path, pdf_path)
}

#[cfg(test)]
mod scratch_tests {
    use super::*;
    #[test]
    fn interrupt_is_scoped_to_one_attempt() -> eyre::Result<()> {
        let first = PdfRun::start("first")?;
        let other = PdfRun::start("second")?;
        assert!(PdfRun::start("first").is_err());
        assert!(interrupt_pdf("first"));
        assert!(first.check().is_err());
        other.check()?;
        drop(first);
        assert!(!interrupt_pdf("first"));
        PdfRun::start("first")?.check()
    }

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

#[cfg(test)]
mod reader_tests {
    use super::*;
    use crate::pdf_reader;

    #[test]
    fn streaming_roundtrip_and_rollback() -> eyre::Result<()> {
        let tmp = PdfScratch::new(&std::env::temp_dir())?;
        let target = tmp.path().join("merged.pdf");
        let bitmap = image::RgbImage::from_pixel(120, 180, image::Rgb([90, 30, 10]));
        let mut writer = PdfWriter::new(&target)?;
        for (id, title, ext) in [(10, "第一章 (上)", "jpg"), (20, "第二章", "png")] {
            let file = tmp.path().join(format!("page.{ext}"));
            bitmap.save(&file)?;
            writer.chapter(id, title)?;
            writer.page(std::fs::read(file)?)?;
        }
        writer.finish()?;
        assert_eq!(Document::load(&target)?.get_pages().len(), 2);
        let chapters = pdf_reader::open(&target)?;
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "第一章 (上)");
        assert_eq!(chapters[1].id, Some(20));
        assert_eq!(
            image::load_from_memory(&chapters[1].read(0)?.0)?.to_rgb8(),
            bitmap
        );
        let original = std::fs::read(&target)?;
        let mut writer = PdfWriter::new(&target)?;
        writer.chapter(30, "empty")?;
        assert!(writer.finish().is_err());
        assert_eq!(std::fs::read(target)?, original);
        assert_eq!(std::fs::read_dir(tmp.path())?.count(), 3);
        Ok(())
    }

    #[test]
    fn legacy_split_merged_and_tagged_pdf() -> eyre::Result<()> {
        let tmp = PdfScratch::new(&std::env::temp_dir())?;
        let root = tmp.path();
        let jpg = root.join("1.jpg");
        let png = root.join("2.png");
        let bitmap = image::RgbImage::from_pixel(120, 180, image::Rgb([90, 30, 10]));
        bitmap.save(&jpg)?;
        bitmap.save(&png)?;
        let a = root.join("第1话 (上).pdf");
        let b = root.join("第2话.pdf");
        create_pdf(vec![jpg.clone(), png.clone()], &a, &[])?;
        create_pdf(vec![png.clone()], &b, &[])?;
        let original = pdf_reader::open(&a)?;
        assert_eq!(original[0].len(), 2);
        assert_eq!(original[0].read(0)?.0.as_ref(), std::fs::read(&jpg)?);
        assert_eq!(
            image::load_from_memory(&original[0].read(1)?.0)?.to_rgb8(),
            bitmap
        );
        let merged = root.join("合并.pdf");
        merge_pdf_file(vec![a.clone(), b.clone()], &merged)?;
        let chapters = pdf_reader::open(&merged)?;
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, "第1话 (上)");
        assert_eq!(chapters[1].title, "第2话");
        assert_eq!(chapters[0].len(), 2);
        assert_eq!(chapters[1].len(), 1);
        create_pdf(vec![jpg], &a, &[(0, 555)])?;
        create_pdf(vec![png], &b, &[(0, 777)])?;
        merge_pdf_file(vec![a, b], &merged)?;
        let chapters = pdf_reader::open(&merged)?;
        assert_eq!(chapters[0].id, Some(555));
        assert_eq!(chapters[1].id, Some(777));
        std::fs::write(
            &merged,
            b"%PDF-1.5\n1 0 obj\n<< /Length 99999999 >>stream\n",
        )?;
        assert!(pdf_reader::open(&merged).is_err());
        Ok(())
    }
}
