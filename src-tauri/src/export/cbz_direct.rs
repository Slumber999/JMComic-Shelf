use std::{
    collections::HashSet,
    io::Write,
    path::Path,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc,
    },
    time::Duration,
};

use eyre::{eyre, WrapErr};
use tauri::AppHandle;
use tauri_specta::Event;
use tokio::{sync::Semaphore, task::JoinSet, time::sleep};
use tracing::instrument;
use zip::{write::SimpleFileOptions, ZipWriter};

use crate::{
    config::ExportSkipMode,
    downloader::download_img_task::{
        calculate_block_num, decode_and_encode_img, fetch_img_with_retry,
    },
    events::ExportCbzEvent,
    export::{
        manager::{ExportTask, ExportTaskKind, ExportTaskState},
        CbzErrorEventGuard, ComicExportLockGuard,
    },
    extensions::{AppHandleExt, EyreReportToMessage},
    jm_client::IMAGE_DOMAIN,
    types::{ChapterInfo, Comic, ComicInfo, DownloadFormat},
    utils,
};

/// 单张图片的下载重试次数
const IMG_RETRY_TIMES: u32 = 3;

/// 单张图片重试的退避间隔：第 n 次重试前等 `n * 这个值`
const IMG_RETRY_INTERVAL: Duration = Duration::from_millis(500);

/// 上报导出进度：已完成的章节数 + 当前章节的图片数
fn emit_progress(
    app: &AppHandle,
    uuid: &str,
    current: usize,
    img_current: Option<u32>,
    img_total: Option<u32>,
    chapter_title: Option<&str>,
) {
    let _ = ExportCbzEvent::Progress {
        uuid: uuid.to_string(),
        current: u32::try_from(current).unwrap_or(u32::MAX),
        img_current,
        img_total,
        chapter_title: chapter_title.map(str::to_string),
    }
    .emit(app);
}

/// 直接导出 cbz，不把图片下载到下载目录
/// - 输出：导出目录/{漫画名}/cbz/{章节标题}.cbz 和 cover.jpg
/// - 进度通过 ExportCbzEvent 上报，会显示在右侧面板的「导出」里
/// - 每本漫画单独处理，失败不影响其他漫画
#[instrument(level = "error", skip_all, fields(comic_ids = ?comic_ids))]
pub async fn export_cbz_without_download(app: AppHandle, comic_ids: Vec<i64>) -> eyre::Result<()> {
    let (interval_sec, img_concurrency) = {
        let config = app.get_config();
        let config = config.read();
        (
            config.download_all_favorites_interval_sec,
            config.img_concurrency,
        )
    };

    for comic_id in comic_ids {
        let comic = match utils::get_comic(app.clone(), comic_id).await {
            Ok(comic) => comic,
            Err(err) => {
                let err_title = format!("获取ID为`{comic_id}`的漫画失败，已跳过");
                tracing::error!(err_title, message = err.to_message());
                sleep(Duration::from_secs(interval_sec)).await;
                continue;
            }
        };

        // 和别的导出共用同一把锁：同一本漫画不能同时有两个导出写同一个目录
        let export_lock = app.get_export_lock().inner().clone();
        if !export_lock.try_acquire(comic.id) {
            let err_title = format!("漫画`{}`正在导出，已跳过", comic.name);
            tracing::error!(err_title, "已有导出在进行");
            sleep(Duration::from_secs(interval_sec)).await;
            continue;
        }
        let _guard = ComicExportLockGuard {
            lock: export_lock.clone(),
            comic_id: comic.id,
        };

        // 每本漫画一个导出任务：暂停 / 继续 / 删除都是按这本漫画来的
        let (export_dir, skip_mode) = {
            let config = app.get_config();
            let config = config.read();
            (config.export_dir.clone(), config.export_skip_mode)
        };
        let comic_export_dir = export_dir.join(utils::filename_filter(&comic.name));
        let total = u32::try_from(comic.chapter_infos.len()).unwrap_or(u32::MAX);
        let task = app.get_export_manager().create_task(
            uuid::Uuid::new_v4().to_string(),
            comic.id,
            comic.name.clone(),
            ExportTaskKind::CbzDirect,
            total,
            comic_export_dir,
        );

        if let Err(err) =
            export_comic_cbz(&app, &comic, img_concurrency, &task, skip_mode, None).await
        {
            let err_title = format!("漫画`{}`导出cbz失败", comic.name);
            tracing::error!(err_title, message = err.to_message());
            task.set_state(ExportTaskState::Failed);
        }

        // 这本已经导完，间歇的等待不算在锁里，免得这段时间挡住「继续导出」
        drop(_guard);
        sleep(Duration::from_secs(interval_sec)).await;
    }

    Ok(())
}

/// 导出目录的「更新库存」：把最新章节里还没导出过的补上
/// - 用 SkipExisting 跑一遍，已存在的 cbz 会自动跳过，所以只会真的导新章节
/// - 返回是否补导了内容（没有缺的章节就什么都不做）
pub async fn export_missing_chapters(app: &AppHandle, comic: &Comic) -> eyre::Result<bool> {
    // 与其它导出互斥：同一本漫画不能同时有两个导出写同一个目录
    let export_lock = app.get_export_lock().inner().clone();
    if !export_lock.try_acquire(comic.id) {
        return Err(eyre!("漫画`{}`正在导出，请稍后再试", comic.name));
    }
    let _guard = ComicExportLockGuard {
        lock: export_lock.clone(),
        comic_id: comic.id,
    };

    if !has_missing_chapter(app, comic) {
        return Ok(false);
    }

    let (img_concurrency, export_dir) = {
        let config = app.get_config();
        let config = config.read();
        (config.img_concurrency, config.export_dir.clone())
    };
    let comic_export_dir = export_dir.join(utils::filename_filter(&comic.name));
    let total = u32::try_from(comic.chapter_infos.len()).unwrap_or(u32::MAX);
    let task = app.get_export_manager().create_task(
        uuid::Uuid::new_v4().to_string(),
        comic.id,
        comic.name.clone(),
        ExportTaskKind::CbzDirect,
        total,
        comic_export_dir,
    );

    export_comic_cbz(
        app,
        comic,
        img_concurrency,
        &task,
        ExportSkipMode::SkipExisting,
        None,
    )
    .await?;
    Ok(true)
}

/// 最新章节表里有没有还没导出成 cbz 的章节
fn has_missing_chapter(app: &AppHandle, comic: &Comic) -> bool {
    let export_dir = app.get_config().read().export_dir.clone();
    let cbz_dir = export_dir
        .join(utils::filename_filter(&comic.name))
        .join("cbz");

    comic.chapter_infos.iter().any(|chapter| {
        !cbz_dir
            .join(format!(
                "{}.cbz",
                utils::filename_filter(&chapter.chapter_title)
            ))
            .exists()
    })
}

/// 继续一个被暂停的免下载直出任务（用「跳过已存在」重跑这本漫画）
pub async fn resume_comic_cbz(
    app: &AppHandle,
    comic: &Comic,
    task: &Arc<ExportTask>,
) -> eyre::Result<()> {
    // 与其它导出互斥：同一本漫画不能同时有两个导出写同一个目录
    let export_lock = app.get_export_lock().inner().clone();
    if !export_lock.try_acquire(comic.id) {
        return Err(eyre!("漫画`{}`正在导出，请稍后再试", comic.name));
    }
    let _guard = ComicExportLockGuard {
        lock: export_lock.clone(),
        comic_id: comic.id,
    };

    let img_concurrency = app.get_config().read().img_concurrency;
    export_comic_cbz(
        app,
        comic,
        img_concurrency,
        task,
        ExportSkipMode::SkipExisting,
        None,
    )
    .await
}

/// 直接导出指定章节的 cbz（免下载，不落下载目录）
/// - 输出和整本直出一致：导出目录/{漫画名}/cbz/{章节标题}.cbz
#[instrument(
    level = "error",
    skip_all,
    fields(comic_id = comic.id, comic_title = comic.name, chapters = chapter_ids.len())
)]
pub async fn export_cbz_chapters_without_download(
    app: AppHandle,
    comic: Comic,
    chapter_ids: Vec<i64>,
) -> eyre::Result<()> {
    // 与其它导出互斥：同一本漫画不能同时有两个导出写同一个目录
    let export_lock = app.get_export_lock().inner().clone();
    if !export_lock.try_acquire(comic.id) {
        return Err(eyre!("漫画`{}`正在导出，请稍后再试", comic.name));
    }
    let _guard = ComicExportLockGuard {
        lock: export_lock.clone(),
        comic_id: comic.id,
    };

    let (img_concurrency, export_dir, skip_mode) = {
        let config = app.get_config();
        let config = config.read();
        (
            config.img_concurrency,
            config.export_dir.clone(),
            config.export_skip_mode,
        )
    };

    let only_chapter_ids: HashSet<i64> = chapter_ids.into_iter().collect();
    let total = u32::try_from(
        comic
            .chapter_infos
            .iter()
            .filter(|chapter| only_chapter_ids.contains(&chapter.chapter_id))
            .count(),
    )
    .unwrap_or(u32::MAX);

    let comic_export_dir = export_dir.join(utils::filename_filter(&comic.name));
    let task = app.get_export_manager().create_task(
        uuid::Uuid::new_v4().to_string(),
        comic.id,
        comic.name.clone(),
        ExportTaskKind::CbzDirect,
        total,
        comic_export_dir,
    );

    if let Err(err) = export_comic_cbz(
        &app,
        &comic,
        img_concurrency,
        &task,
        skip_mode,
        Some(&only_chapter_ids),
    )
    .await
    {
        let err_title = format!("漫画{}导出指定章节cbz失败", comic.name);
        tracing::error!(err_title, message = err.to_message());
        task.set_state(ExportTaskState::Failed);
        return Err(err);
    }

    Ok(())
}

#[instrument(
    level = "error",
    skip_all,
    fields(comic_id = comic.id, comic_title = comic.name, chapters = comic.chapter_infos.len())
)]
/// only_chapter_ids 为 None 时导出整本，Some 时只导出这些章节
async fn export_comic_cbz(
    app: &AppHandle,
    comic: &Comic,
    img_concurrency: usize,
    task: &Arc<ExportTask>,
    skip_mode: ExportSkipMode,
    only_chapter_ids: Option<&HashSet<i64>>,
) -> eyre::Result<()> {
    let (export_dir, download_format) = {
        let config = app.get_config();
        let config = config.read();
        (config.export_dir.clone(), config.download_format)
    };

    let comic_export_dir = export_dir.join(utils::filename_filter(&comic.name));
    let cbz_dir = comic_export_dir.join("cbz");
    std::fs::create_dir_all(&cbz_dir).wrap_err(format!("创建目录`{}`失败", cbz_dir.display()))?;

    // 导出目录也写一份元数据，这样「本地库存」可以直接读导出目录
    if let Err(err) = comic.save_metadata_to_dir(&comic_export_dir) {
        let err_title = format!("漫画`{}`写入导出目录元数据失败", comic.name);
        tracing::error!(err_title, message = err.to_message());
    }
    // 导出目录内容变了，本地库索引（本地标签云等）要重建
    crate::local_index::invalidate();

    // 需要导出的章节（整本，或调用方指定的那些）
    let chapters: Vec<&ChapterInfo> = comic
        .chapter_infos
        .iter()
        .filter(|chapter| only_chapter_ids.is_none_or(|ids| ids.contains(&chapter.chapter_id)))
        .collect();

    let uuid = task.uuid.clone();
    let total = chapters.len();
    task.set_progress(0, u32::try_from(total).unwrap_or(u32::MAX));
    let _ = ExportCbzEvent::Start {
        uuid: uuid.clone(),
        comic_title: comic.name.clone(),
        total: u32::try_from(total).unwrap_or(u32::MAX),
    }
    .emit(app);

    let mut error_event_guard = CbzErrorEventGuard {
        uuid: uuid.clone(),
        app: app.clone(),
        success: false,
    };

    // 封面失败不影响章节导出
    if let Err(err) = download_cover(app, comic, &cbz_dir).await {
        let err_title = format!("漫画`{}`下载封面失败", comic.name);
        tracing::error!(err_title, message = err.to_message());
    }

    let sem = Arc::new(Semaphore::new(img_concurrency.max(1)));

    // 用来判断「整本都没导出成功」：这种情况任务不该报完成
    let mut attempted_chapters = 0usize;
    let mut failed_chapters = 0usize;

    for (index, chapter_info) in chapters.into_iter().enumerate() {
        if task.is_paused() || task.is_deleted() {
            break;
        }

        let chapter_title = &chapter_info.chapter_title;
        let cbz_path = cbz_dir.join(format!("{}.cbz", utils::filename_filter(chapter_title)));

        // 跳过策略：SkipExisting 和 SkipExported 都以「文件已存在」为准
        // （直接导出没有下载目录，所以无法记录「曾导出过」的状态）
        let should_skip = match skip_mode {
            ExportSkipMode::None => false,
            _ => cbz_path.exists(),
        };

        if should_skip {
            emit_progress(app, &uuid, index + 1, None, None, Some(chapter_title));
            task.set_progress(
                u32::try_from(index + 1).unwrap_or(u32::MAX),
                u32::try_from(total).unwrap_or(u32::MAX),
            );
            continue;
        }

        attempted_chapters += 1;

        match export_chapter_cbz(
            app,
            comic,
            chapter_info,
            &cbz_path,
            download_format,
            sem.clone(),
            &uuid,
            index,
            task,
        )
        .await
        {
            Ok(()) => tracing::info!("章节`{chapter_title}`导出cbz成功"),
            Err(err) => {
                if task.is_paused() || task.is_deleted() {
                    // 被暂停或被删除，不算失败
                    tracing::info!("章节`{chapter_title}`导出被中断");
                } else {
                    failed_chapters += 1;
                    let err_title = format!("章节`{chapter_title}`导出cbz失败");
                    tracing::error!(err_title, message = err.to_message());
                    emit_progress(app, &uuid, index + 1, None, None, Some(chapter_title));
                }
            }
        }

        if task.is_paused() || task.is_deleted() {
            break;
        }

        task.set_progress(
            u32::try_from(index + 1).unwrap_or(u32::MAX),
            u32::try_from(total).unwrap_or(u32::MAX),
        );
    }

    // 每一章都失败（多半是断网或图片 CDN 不通）就不算完成，
    if attempted_chapters > 0 && failed_chapters == attempted_chapters {
        return Err(eyre!("所有章节都没能导出，请检查网络连接后重试").into());
    }

    error_event_guard.success = true;

    // 被暂停或被删除：不发完成事件
    if task.is_paused() || task.is_deleted() {
        tracing::info!("导出任务已暂停或被删除");
        return Ok(());
    }

    task.set_state(ExportTaskState::Completed);

    let _ = ExportCbzEvent::End {
        uuid,
        comic_id: comic.id,
        chapter_export_dir: cbz_dir,
    }
    .emit(app);

    Ok(())
}

#[allow(clippy::too_many_arguments)]
#[instrument(
    level = "error",
    skip_all,
    fields(chapter_id = chapter_info.chapter_id, chapter_title = chapter_info.chapter_title)
)]
async fn export_chapter_cbz(
    app: &AppHandle,
    comic: &Comic,
    chapter_info: &ChapterInfo,
    cbz_path: &Path,
    download_format: DownloadFormat,
    sem: Arc<Semaphore>,
    uuid: &str,
    chapters_done: usize,
    task: &Arc<ExportTask>,
) -> eyre::Result<()> {
    let img_tasks = chapter_images(app, chapter_info, download_format).await?;
    let img_total = u32::try_from(img_tasks.len()).unwrap_or(u32::MAX);
    let img_done = Arc::new(AtomicU32::new(0));

    // 这一章刚开始，先报一次进度
    emit_progress(
        app,
        uuid,
        chapters_done,
        Some(0),
        Some(img_total),
        Some(&chapter_info.chapter_title),
    );

    let chapter_title = chapter_info.chapter_title.clone();
    let mut join_set = JoinSet::new();
    for (index, url, block_num, ext) in img_tasks {
        let app = app.clone();
        let sem = sem.clone();
        let uuid = uuid.to_string();
        let img_done = img_done.clone();
        let chapter_title = chapter_title.clone();
        let task = task.clone();

        join_set.spawn(async move {
            let _permit = sem.acquire_owned().await.map_err(eyre::Report::from)?;

            if task.is_paused() || task.is_deleted() {
                return Err(eyre!("导出已暂停"));
            }

            let data = download_and_encode_img(&app, &url, block_num, download_format).await?;
            let done = img_done.fetch_add(1, Ordering::Relaxed) + 1;
            emit_progress(
                &app,
                &uuid,
                chapters_done,
                Some(done),
                Some(img_total),
                Some(&chapter_title),
            );
            Ok::<_, eyre::Report>((index, ext, data))
        });
    }

    let mut images: Vec<(usize, String, Vec<u8>)> = Vec::new();
    while let Some(result) = join_set.join_next().await {
        let (index, ext, data) = result.map_err(eyre::Report::from)??;
        images.push((index, ext, data));
    }

    // 中途被暂停/删除：这一章不写文件，继续时会从头重新导
    if task.is_paused() || task.is_deleted() {
        return Err(eyre!("导出已暂停"));
    }
    images.sort_by_key(|(index, _, _)| *index);

    // 生成 ComicInfo.xml
    let comic_info = ComicInfo::from(comic, chapter_info);
    let cfg = yaserde::ser::Config {
        perform_indent: true,
        ..Default::default()
    };
    let comic_info_xml = yaserde::ser::to_string_with_config(&comic_info, &cfg)
        .map_err(|err_msg| eyre!("序列化`ComicInfo.xml`失败: {err_msg}"))?;

    let tmp_path = cbz_path.with_extension("cbz.tmp");
    let tmp_path_for_write = tmp_path.clone();
    let cbz_path_for_write = cbz_path.to_path_buf();
    // 多章漫画：封面不是第一页第一张，和下载目录用同一张 cover.jpg
    let with_cover = comic.chapter_infos.len() > 1;
    let write_result = tokio::task::spawn_blocking(move || {
        write_cbz(
            &tmp_path_for_write,
            &cbz_path_for_write,
            &comic_info_xml,
            &images,
            with_cover,
        )
    })
    .await
    .map_err(eyre::Report::from)?;

    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }
    write_result?;

    // 这一章完成
    emit_progress(
        app,
        uuid,
        chapters_done + 1,
        Some(img_total),
        Some(img_total),
        Some(&chapter_info.chapter_title),
    );

    Ok(())
}

/// 取一张图片并还原拼图、按目标格式编码：下载或解码失败都按导出路径的策略重试
pub(super) async fn chapter_images(
    app: &AppHandle,
    chapter_info: &ChapterInfo,
    download_format: DownloadFormat,
) -> eyre::Result<Vec<(usize, String, u32, String)>> {
    let chapter_id = chapter_info.chapter_id;
    let jm_client = app.get_jm_client();

    let (scramble_id, chapter_resp) = tokio::try_join!(
        jm_client.get_scramble_id(chapter_id),
        jm_client.get_chapter(chapter_id)
    )
    .wrap_err("获取章节图片链接失败")?;

    // (原始序号, 图片url, block_num, 扩展名)
    let mut img_tasks: Vec<(usize, String, u32, String)> = Vec::new();
    for (index, filename) in chapter_resp.images.into_iter().enumerate() {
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
            img_tasks.push((index, url, 0, "gif".to_string()));
        } else if ext == "webp" {
            let block_num = calculate_block_num(scramble_id, chapter_id, file_stem);
            img_tasks.push((
                index,
                url,
                block_num,
                download_format.extension().to_string(),
            ));
        }
    }

    if img_tasks.is_empty() {
        return Err(eyre!("没有可导出的图片"));
    }

    Ok(img_tasks)
}

pub(super) async fn download_and_encode_img(
    app: &AppHandle,
    url: &str,
    block_num: u32,
    download_format: DownloadFormat,
) -> eyre::Result<Vec<u8>> {
    fetch_img_with_retry(
        app,
        url,
        IMG_RETRY_TIMES,
        IMG_RETRY_INTERVAL,
        |img_data, src_format| async move {
            match tokio::task::spawn_blocking(move || {
                decode_and_encode_img(&img_data, src_format, block_num, download_format)
            })
            .await
            {
                Ok(encoded) => encoded,
                Err(err) => Err(eyre::Report::from(err)),
            }
        },
    )
    .await
}

async fn download_cover(app: &AppHandle, comic: &Comic, cbz_dir: &Path) -> eyre::Result<()> {
    let url = format!("https://cdn-msp3.18comic.vip/media/albums/{}.jpg", comic.id);
    let (img_data, _format) = app
        .get_jm_client()
        .get_img_data_and_format(&url)
        .await
        .wrap_err(format!("下载封面`{url}`失败"))?;

    std::fs::write(cbz_dir.join("cover.jpg"), img_data).wrap_err("保存封面失败")?;

    Ok(())
}

fn write_cbz(
    tmp_path: &Path,
    cbz_path: &Path,
    comic_info_xml: &str,
    images: &[(usize, String, Vec<u8>)],
    with_cover: bool,
) -> eyre::Result<()> {
    let file = std::fs::File::create(tmp_path)
        .wrap_err(format!("创建文件`{}`失败", tmp_path.display()))?;
    let mut zip_writer = ZipWriter::new(file);
    // 图片本身已经压缩过，用 Stored 最快（zip 的默认值在启用 deflate 特性后会变成 Deflated）
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    zip_writer
        .start_file("ComicInfo.xml", options)
        .wrap_err("在cbz中创建`ComicInfo.xml`失败")?;
    zip_writer
        .write_all(comic_info_xml.as_bytes())
        .wrap_err("写入`ComicInfo.xml`失败")?;

    // 多章漫画把目录里的封面放第一张（与下载目录封面同一张）
    if with_cover {
        if let Some(dir) = cbz_path.parent() {
            let cover = dir.join("cover.jpg");
            if cover.is_file() {
                zip_writer
                    .start_file("0000_cover.jpg", options)
                    .wrap_err("在cbz中创建封面条目失败")?;
                let data = std::fs::read(&cover).wrap_err("读取封面失败")?;
                zip_writer.write_all(&data).wrap_err("写入封面失败")?;
            }
        }
    }

    for (index, ext, data) in images {
        let name = format!("{:04}.{ext}", index + 1);
        zip_writer
            .start_file(name, options)
            .wrap_err("在cbz中创建图片条目失败")?;
        zip_writer.write_all(data).wrap_err("写入图片失败")?;
    }

    zip_writer
        .finish()
        .wrap_err(format!("关闭`{}`失败", tmp_path.display()))?;

    if cbz_path.exists() {
        std::fs::remove_file(cbz_path)
            .wrap_err(format!("删除旧的cbz`{}`失败", cbz_path.display()))?;
    }
    std::fs::rename(tmp_path, cbz_path).wrap_err(format!(
        "将`{}`重命名为`{}`失败",
        tmp_path.display(),
        cbz_path.display()
    ))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    /// 验证 cbz 内的结构：ComicInfo.xml + 按序号命名的图片
    #[test]
    fn write_cbz_should_write_comic_info_and_sorted_images() {
        let dir =
            std::env::temp_dir().join(format!("jmcomic-shelf-cbz-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let tmp_path = dir.join("第1话.cbz.tmp");
        let cbz_path = dir.join("第1话.cbz");
        let images = vec![
            (0usize, "jpg".to_string(), b"first".to_vec()),
            (1usize, "jpg".to_string(), b"second".to_vec()),
        ];

        write_cbz(&tmp_path, &cbz_path, "<ComicInfo />", &images, false).unwrap();
        assert!(!tmp_path.exists());
        assert!(cbz_path.exists());

        let file = std::fs::File::open(&cbz_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut names = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_string())
            .collect::<Vec<String>>();
        names.sort();
        assert_eq!(
            names,
            vec![
                "0001.jpg".to_string(),
                "0002.jpg".to_string(),
                "ComicInfo.xml".to_string(),
            ]
        );

        let mut content = String::new();
        archive
            .by_name("0002.jpg")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "second");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
