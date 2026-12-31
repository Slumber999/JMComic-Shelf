//! 阅读器独立窗口：全局最多一个，主窗口可随时切换它显示的漫画

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};
#[cfg(desktop)]
use tauri::{Emitter, WebviewUrl, WebviewWindowBuilder};

use crate::{
    errors::{CommandError, CommandResult},
    types::Comic,
};

/// 阅读窗口的标签：标签唯一，所以最多只会存在一个阅读窗口
pub const READER_WINDOW_LABEL: &str = "reader";
/// 主窗口切换阅读漫画时推给阅读窗口的事件名
#[cfg(desktop)]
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

// 宽度沿用逻辑像素，位置使用桌面物理坐标，支持副屏负坐标与不同缩放比例。
#[cfg(desktop)]
#[derive(Default, Clone, Copy, Serialize, Deserialize)]
struct Geometry {
    width: Option<u32>,
    position: Option<(i32, i32)>,
}

#[cfg(desktop)]
pub struct ReaderGeometry(RwLock<Geometry>);

#[cfg(desktop)]
impl ReaderGeometry {
    pub fn load(dir: &std::path::Path) -> Self {
        let saved = std::fs::read(dir.join("reader-window.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_else(|| Geometry {
                width: std::fs::read(dir.join("reader-width.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok()),
                position: None,
            });
        Self(RwLock::new(saved))
    }
}

#[cfg(desktop)]
pub fn remember_geometry(window: &tauri::Window, event: &tauri::WindowEvent) {
    use tauri::WindowEvent::{Moved, Resized};
    if !matches!(event, Moved(_) | Resized(_))
        || window.is_maximized().unwrap_or(true)
        || window.is_minimized().unwrap_or(true)
        || window.is_fullscreen().unwrap_or(true)
    {
        return;
    }
    let state = window.state::<ReaderGeometry>();
    match event {
        Moved(pos) => state.0.write().position = Some((pos.x, pos.y)),
        Resized(size) => {
            let Ok(scale) = window.scale_factor() else {
                return;
            };
            let width = (f64::from(size.width) / scale).round() as u32;
            if width >= 420 {
                state.0.write().width = Some(width);
            }
        }
        _ => {}
    }
}

#[cfg(desktop)]
pub fn save_geometry(app: &AppHandle) {
    let saved = *app.state::<ReaderGeometry>().0.read();
    let result = (|| -> eyre::Result<()> {
        let path = app.path().app_data_dir()?.join("reader-window.json");
        crate::utils::write_file_atomic(&path, &serde_json::to_string(&saved)?)?;
        Ok(())
    })();
    if let Err(err) = result {
        tracing::warn!("保存阅读器窗口位置和宽度失败：{err}");
    }
}

#[cfg(desktop)]
fn title_visible((x, y): (i32, i32), origin: (i32, i32), size: (u32, u32)) -> bool {
    // 允许系统的隐形边框略微超出屏幕，但要能抓住标题栏拖回窗口。
    let dx = i64::from(x) - i64::from(origin.0);
    let dy = i64::from(y) - i64::from(origin.1);
    (-32..=i64::from(size.0) - 120).contains(&dx) && (-16..=i64::from(size.1) - 80).contains(&dy)
}

#[cfg(all(test, desktop))]
#[test]
fn restore_only_reachable_reader_positions() {
    let screen = (1920, 1080);
    assert!(title_visible((-1750, 40), (-1920, 0), screen));
    assert!(title_visible((-8, -8), (0, 0), screen));
    assert!(!title_visible((-1750, 40), (0, 0), screen));
    assert!(!title_visible((1910, 260), (0, 0), screen));
    assert!(!title_visible((200, 1070), (0, 0), screen));
    assert!(!title_visible((i32::MIN, i32::MIN), (1920, 0), screen));
}

#[cfg(desktop)]
fn reader_width(saved: Option<u32>, screen_width: Option<f64>) -> f64 {
    let preferred = f64::from(saved.filter(|w| *w >= 420).unwrap_or(640));
    screen_width.map_or(preferred, |w| preferred.min((w - 32.0).max(420.0)))
}

#[cfg(all(test, desktop))]
#[test]
fn restore_reader_width_independent_of_main_window() {
    assert_eq!(reader_width(None, Some(1920.0)), 640.0);
    assert_eq!(reader_width(Some(910), Some(1920.0)), 910.0);
    assert_eq!(reader_width(Some(520), Some(1920.0)), 520.0);
    assert_eq!(reader_width(Some(1400), Some(1024.0)), 992.0);
    assert_eq!(reader_width(Some(0), None), 640.0);
}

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
        let _ = app.emit_to(
            READER_WINDOW_LABEL,
            READER_WINDOW_TARGET_EVENT,
            target.clone(),
        );
        return Ok(());
    }

    let (width, height, position) = initial_reader_geometry(app);

    let window = WebviewWindowBuilder::new(
        app,
        READER_WINDOW_LABEL,
        WebviewUrl::App("index.html".into()),
    )
    .title("禁漫书架 · 阅读")
    .visible(position.is_none())
    .inner_size(width, height)
    .min_inner_size(420.0, 500.0)
    .build()
    .map_err(|err| CommandError::from("打开阅读窗口失败", err))?;

    if let Some((x, y)) = position {
        // position() 接收逻辑坐标，改用物理坐标定位，避免跨屏缩放时偏移。
        if let Err(err) = window.set_position(tauri::PhysicalPosition::new(x, y)) {
            tracing::warn!("恢复阅读器窗口位置失败：{err}");
        }
        window
            .show()
            .map_err(|err| CommandError::from("打开阅读窗口失败", err))?;
        let _ = window.set_focus();
    }
    if let Ok(pos) = window.outer_position() {
        app.state::<ReaderGeometry>().0.write().position = Some((pos.x, pos.y));
    }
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
fn initial_reader_geometry(app: &AppHandle) -> (f64, f64, Option<(i32, i32)>) {
    let height = app
        .try_state::<ReaderInitialHeight>()
        .map_or(720.0, |h| h.0);
    let saved = *app.state::<ReaderGeometry>().0.read();
    let restored = saved.position.and_then(|pos| {
        let monitor = app.available_monitors().ok()?.into_iter().find(|screen| {
            let origin = screen.position();
            let size = screen.size();
            title_visible(pos, (origin.x, origin.y), (size.width, size.height))
        })?;
        Some((pos, monitor))
    });
    let (position, monitor) = match restored {
        Some((pos, monitor)) => (Some(pos), Some(monitor)),
        None => (
            None,
            app.get_webview_window("main")
                .and_then(|w| w.current_monitor().ok().flatten()),
        ),
    };
    let screen_width = monitor.map(|m| f64::from(m.size().width) / m.scale_factor());
    (
        reader_width(saved.width, screen_width),
        height.max(500.0),
        position,
    )
}

/// 阅读窗口启动时取初始目标（主窗口发事件时它可能还没注册监听）
#[tauri::command(async)]
#[specta::specta]
pub fn get_reader_window_target(app: AppHandle) -> Option<ReaderWindowTarget> {
    app.state::<ReaderWindowTargetState>().0.read().clone()
}
