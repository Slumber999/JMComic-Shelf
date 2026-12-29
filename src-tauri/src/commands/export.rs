use std::time::Duration;

use eyre::{eyre, WrapErr};
use tauri::AppHandle;
use tokio::time::sleep;
use tracing::instrument;

use crate::config::ExportSkipMode;
use crate::errors::{CommandError, CommandResult};
use crate::export::manager::{ExportTaskKind, ExportTaskState};
use crate::extensions::{AppHandleExt, EyreReportToMessage};
use crate::local_index;
use crate::types::Comic;
use crate::{export, utils};
/// 导出目录的「更新库存」：去接口拉每本导出漫画的最新章节，只补导还没导出过的那些
/// - 返回补导了几本漫画
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all)]
pub async fn update_exported_comics(app: AppHandle) -> CommandResult<u32> {
    let interval_sec = app
        .get_config()
        .read()
        .update_downloaded_comics_interval_sec;
    let exported_comics = local_index::export_comics(&app);
    if exported_comics.is_empty() {
        return Ok(0);
    }

    let mut updated = 0;
    for (comic_id, comic_title, _) in exported_comics {
        let comic = match utils::get_comic(app.clone(), comic_id).await {
            Ok(comic) => comic,
            Err(err) => {
                let err_title = format!("更新导出目录过程中，获取漫画`{comic_title}`失败，已跳过");
                let err = err.wrap_err("可能是频率太高，请手动去`配置`里调整`更新库存时，每处理完一个已下载的漫画后休息`");
                tracing::error!(err_title, message = err.to_message());
                sleep(Duration::from_secs(interval_sec)).await;
                continue;
            }
        };

        match export::export_missing_chapters(&app, &comic).await {
            Ok(true) => updated += 1,
            Ok(false) => {}
            Err(err) => {
                let err_title = format!("漫画`{comic_title}`补导章节失败");
                tracing::error!(err_title, message = err.to_message());
            }
        }

        sleep(Duration::from_secs(interval_sec)).await;
    }

    Ok(updated)
}

#[tauri::command(async)]
#[specta::specta]
#[allow(clippy::needless_pass_by_value)]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, comic_title = comic.name))]
pub fn export_cbz(app: AppHandle, comic: Comic) -> CommandResult<()> {
    let skip_mode = app.get_config().read().export_skip_mode;
    let total = u32::try_from(
        comic
            .chapter_infos
            .iter()
            .filter(|chapter| chapter.is_downloaded.unwrap_or(false))
            .count(),
    )
    .unwrap_or(u32::MAX);
    let comic_export_dir = comic
        .get_comic_export_dir(&app)
        .map_err(|err| CommandError::from("导出cbz失败", err))?;

    let task = app.get_export_manager().create_task(
        comic.id,
        comic.name.clone(),
        ExportTaskKind::Cbz,
        total,
        comic_export_dir,
        None,
    );

    export::cbz(&app, &comic, &task, skip_mode).map_err(|err| {
        task.set_state(ExportTaskState::Failed);
        CommandError::from("导出cbz失败", err)
    })?;

    Ok(())
}

#[tauri::command(async)]
#[specta::specta]
#[allow(clippy::needless_pass_by_value)]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, comic_title = comic.name))]
pub fn export_pdf(app: AppHandle, comic: Comic, task_id: String) -> CommandResult<()> {
    export::pdf(&app, &comic, task_id).map_err(|err| CommandError::from("导出pdf失败", err))?;
    Ok(())
}

#[tauri::command(async)]
#[specta::specta]
#[allow(clippy::needless_pass_by_value)]
pub fn export_cbz_chapters(
    app: AppHandle,
    comic: Comic,
    chapter_ids: Vec<i64>,
) -> CommandResult<()> {
    let comic_title = comic.name.clone();
    let total = u32::try_from(
        comic
            .chapter_infos
            .iter()
            .filter(|chapter| {
                chapter.is_downloaded.unwrap_or(false) && chapter_ids.contains(&chapter.chapter_id)
            })
            .count(),
    )
    .unwrap_or(u32::MAX);
    let comic_export_dir = comic
        .get_comic_export_dir(&app)
        .map_err(|err| CommandError::from("导出指定章节cbz失败", err))?;

    let task = app.get_export_manager().create_task(
        comic.id,
        comic_title.clone(),
        ExportTaskKind::Cbz,
        total,
        comic_export_dir,
        Some(chapter_ids.into_iter().collect()),
    );

    export::cbz(&app, &comic, &task, ExportSkipMode::None)
        .wrap_err(format!("漫画`{comic_title}`导出指定章节cbz失败"))
        .map_err(|err| {
            task.set_state(ExportTaskState::Failed);
            CommandError::from("导出指定章节cbz失败", err)
        })?;
    Ok(())
}

#[tauri::command(async)]
#[specta::specta]
#[allow(clippy::needless_pass_by_value)]
pub fn export_pdf_chapters(
    app: AppHandle,
    comic: Comic,
    chapter_ids: Vec<i64>,
    task_id: String,
) -> CommandResult<()> {
    let comic_title = comic.name.clone();
    export::pdf_chapters(&app, &comic, chapter_ids, task_id)
        .wrap_err(format!("漫画`{comic_title}`导出指定章节pdf失败"))
        .map_err(|err| CommandError::from("导出指定章节pdf失败", err))?;
    Ok(())
}

/// 暂停导出任务：当前章节做完后停下，任务留在暂停状态
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(uuid = uuid))]
pub fn pause_export_task(app: AppHandle, uuid: String) -> CommandResult<()> {
    let Some(task) = app.get_export_manager().get(&uuid) else {
        return Err(CommandError::from(
            "暂停导出任务失败",
            eyre!("未找到导出任务 {uuid}"),
        ));
    };

    task.set_state(ExportTaskState::Paused);
    Ok(())
}

/// 继续导出任务：用「跳过已存在」重新跑一遍，已经导完的章节会跳过
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(uuid = uuid))]
pub async fn resume_export_task(app: AppHandle, uuid: String) -> CommandResult<()> {
    let Some(task) = app.get_export_manager().get(&uuid) else {
        return Err(CommandError::from(
            "继续导出任务失败",
            eyre!("未找到导出任务 {uuid}"),
        ));
    };

    task.set_state(ExportTaskState::Exporting);

    match task.kind {
        ExportTaskKind::Cbz => {
            let Some(comic) = load_local_comic(&app, task.comic_id) else {
                task.set_state(ExportTaskState::Failed);
                return Err(CommandError::from(
                    "继续导出任务失败",
                    eyre!("本地找不到这本漫画的元数据，无法继续导出"),
                ));
            };

            tauri::async_runtime::spawn_blocking(move || {
                if let Err(err) = export::cbz(&app, &comic, &task, ExportSkipMode::SkipExisting) {
                    let err_title = "继续导出cbz失败";
                    let message = err.to_message();
                    tracing::error!(err_title, message);
                    task.set_state(ExportTaskState::Failed);
                }
            });
        }
        ExportTaskKind::CbzDirect => {
            let comic = utils::get_comic(app.clone(), task.comic_id)
                .await
                .map_err(|err| {
                    task.set_state(ExportTaskState::Failed);
                    CommandError::from("继续导出任务失败", err)
                })?;

            tauri::async_runtime::spawn(async move {
                if let Err(err) = export::resume_comic_cbz(&app, &comic, &task).await {
                    let err_title = "继续导出cbz失败";
                    let message = err.to_message();
                    tracing::error!(err_title, message);
                    task.set_state(ExportTaskState::Failed);
                }
            });
        }
    }

    Ok(())
}

/// 删除导出任务；delete_files 为 true 时连这本漫画的导出目录一起删掉
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(uuid = uuid))]
pub fn delete_export_task(app: AppHandle, uuid: String, delete_files: bool) -> CommandResult<()> {
    app.get_export_manager()
        .delete_task(&uuid, delete_files)
        .map_err(|err| CommandError::from("删除导出任务失败", err))?;
    Ok(())
}

/// 前端挂载后同步一次导出任务，把恢复出来的任务补进列表
#[tauri::command(async)]
#[specta::specta]
pub fn sync_export_tasks(app: AppHandle) {
    app.get_export_manager().sync_tasks();
}

/// 从本地下载目录的元数据里还原 Comic（继续导出时用）
fn load_local_comic(app: &AppHandle, comic_id: i64) -> Option<Comic> {
    let (comic_download_dir, _comic_title) = local_index::comic_dir_and_name(app, comic_id)?;
    Comic::from_metadata(&comic_download_dir.join("元数据.json")).ok()
}

#[allow(clippy::needless_pass_by_value)]
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all)]
pub async fn export_cbz_without_download(app: AppHandle, comic_ids: Vec<i64>) -> CommandResult<()> {
    export::export_cbz_without_download(app, comic_ids)
        .await
        .map_err(|err| CommandError::from("导出cbz失败", err))?;
    Ok(())
}

/// 章节详情页的「免下载直出」：只导出选中的章节，不先下载到下载目录
#[allow(clippy::needless_pass_by_value)]
#[tauri::command(async)]
#[specta::specta]
#[instrument(level = "error", skip_all, fields(comic_id = comic.id, chapters = chapter_ids.len()))]
pub async fn export_cbz_chapters_without_download(
    app: AppHandle,
    comic: Comic,
    chapter_ids: Vec<i64>,
) -> CommandResult<()> {
    // 后台跑完整导出，命令立即返回，和下载一致
    let comic_title = comic.name.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(err) =
            export::export_cbz_chapters_without_download(app, comic, chapter_ids).await
        {
            let err_title = format!("漫画`{comic_title}`导出指定章节cbz失败");
            tracing::error!(err_title, message = err.to_message());
        }
    });
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn interrupt_pdf(task_id: String) -> bool {
    crate::export::interrupt_pdf(&task_id)
}
