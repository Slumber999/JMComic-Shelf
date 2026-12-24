//! 阅读器独立窗口：全局最多一个，主窗口可随时切换它显示的漫画

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
#[cfg(desktop)]
use tauri::{Emitter, WebviewUrl, WebviewWindowBuilder};

use crate::{errors::{CommandError, CommandResult}, types::Comic};

/// 阅读窗口的标签：标签唯一，所以最多只会存在一个阅读窗口
pub const READER_WINDOW_LABEL: &str = "reader";
/// 主窗口切换阅读漫画时推给阅读窗口的事件名
pub const READER_WINDOW_TARGET_EVENT: &str = "reader-window-target";

/// 阅读窗口要显示的漫画：传 comic 表示本地库存，只传 comic_id 表示从网络读
#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReaderWindowTarget {
    pub comic: Option<Comic>,
    pub comic_id: Option<i64>,
}

/// 主窗口最后一次指定的目标：阅读窗口刚建好时用它取初始值
#[derive(Default)]
pub struct ReaderWindowTargetState(RwLock<Option<ReaderWindowTarget>>);

/// 阅读器只沿用启动时的高度，宽度独立于主窗口。
#[cfg(desktop)]
pub struct ReaderInitialHeight(pub f64);

#[tauri::command(async)]
#[specta::specta]
pub fn open_reader_window(app: AppHandle, target: ReaderWindowTarget) -> CommandResult<()> {
    *app.state::<ReaderWindowTargetState>().0.write() = Some(target.clone());
    open_reader_window_platform(&app, &target)
}

/// 桌面：开独立阅读窗口（已有就复用）
#[cfg(desktop)]
fn open_reader_window_platform(app: &AppHandle, target: &ReaderWindowTarget) -> CommandResult<()> {
    // 已经开着阅读窗口就复用：聚焦 + 通知它换漫画
    if let Some(window) = app.get_webview_window(READER_WINDOW_LABEL) {
        let _ = window.set_focus();
        let _ = app.emit_to(READER_WINDOW_LABEL, READER_WINDOW_TARGET_EVENT, target.clone());
        return Ok(());
    }

    let (width, height) = initial_reader_window_size(app);

    WebviewWindowBuilder::new(app, READER_WINDOW_LABEL, WebviewUrl::App("index.html".into()))
        .title("禁漫书架 · 阅读")
        .inner_size(width, height)
        .min_inner_size(420.0, 500.0)
        .build()
        .map_err(|err| CommandError::from("打开阅读窗口失败", err))?;

    Ok(())
}

#[cfg(mobile)]
fn open_reader_window_platform(
    _app: &AppHandle,
    _target: &ReaderWindowTarget,
) -> CommandResult<()> {
    Err(CommandError::from(
        "打开阅读窗口失败",
        eyre::eyre!("移动端不支持独立阅读窗口"),
    ))
}

#[cfg(desktop)]
fn initial_reader_window_size(app: &AppHandle) -> (f64, f64) {
    let height = app.try_state::<ReaderInitialHeight>().map_or(720.0, |h| h.0);
    let screen_width = app
        .get_webview_window("main")
        .and_then(|window| window.current_monitor().ok().flatten())
        .map(|monitor| f64::from(monitor.size().width) / monitor.scale_factor());
    let width = screen_width.map_or(640.0, |w| (w - 32.0).clamp(420.0, 640.0));
    (width, height.max(500.0))
}

/// 阅读窗口启动时取初始目标（主窗口发事件时它可能还没注册监听）
#[tauri::command(async)]
#[specta::specta]
pub fn get_reader_window_target(app: AppHandle) -> Option<ReaderWindowTarget> {
    app.state::<ReaderWindowTargetState>().0.read().clone()
}
