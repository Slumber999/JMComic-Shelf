use std::{io::Write, sync::OnceLock};

use eyre::{OptionExt, WrapErr};
use notify::{RecommendedWatcher, Watcher};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;
use tracing::{instrument, Instrument, Level, Subscriber};
use tracing_appender::{
    non_blocking::WorkerGuard,
    rolling::{RollingFileAppender, Rotation},
};
use tracing_error::ErrorLayer;
use tracing_subscriber::{
    filter::{filter_fn, FilterExt, Targets},
    fmt::{format::JsonFields, layer, time::LocalTime, MakeWriter},
    layer::SubscriberExt,
    registry::LookupSpan,
    util::SubscriberInitExt,
    Layer, Registry,
};

use crate::{
    errors::human_message,
    events::LogEvent,
    extensions::{AppHandleExt, EyreReportToMessage},
};

struct LogEventWriter {
    app: AppHandle,
}

impl Write for LogEventWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let json_raw = ui_brief(&String::from_utf8_lossy(buf));
        let _ = LogEvent { json_raw }.emit(&self.app);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// 前端拿到这条日志会直接弹通知。后台任务的错误日志里 message 是 eyre 报告的 Debug
/// 文本（带 Location / SpanTrace 和整条原因链），整段弹给用户等于没说；
/// 只在这一路换成「人话」，文件和控制台日志保持原样。
fn ui_brief(json_raw: &str) -> String {
    // 报告转储才会带上这两个标记，普通日志不做 JSON 解析
    if !json_raw.contains("Location:") && !json_raw.contains("SpanTrace:") {
        return json_raw.to_string();
    }

    let Ok(mut event) = serde_json::from_str::<serde_json::Value>(json_raw) else {
        return json_raw.to_string();
    };
    let Some(message) = event
        .get("fields")
        .and_then(|fields| fields.get("message"))
        .and_then(serde_json::Value::as_str)
    else {
        return json_raw.to_string();
    };

    let brief = human_message(message);
    if brief == message {
        return json_raw.to_string();
    }
    event["fields"]["message"] = serde_json::Value::String(brief);
    event.to_string()
}

struct LogEventWriterFactory {
    app: AppHandle,
}

impl MakeWriter<'_> for LogEventWriterFactory {
    type Writer = LogEventWriter;

    fn make_writer(&self) -> Self::Writer {
        LogEventWriter {
            app: self.app.clone(),
        }
    }
}

/// tracing 的全局 subscriber 只能装一次：重复 init 会 panic（SetGlobalDefaultError），
/// release 的 panic=abort 会直接把进程带走（设备上 20:40 的 SIGABRT 就是这个）
static INITIALIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static RELOAD_FN: OnceLock<Box<dyn Fn() -> eyre::Result<()> + Send + Sync>> = OnceLock::new();
static GUARD: OnceLock<parking_lot::Mutex<Option<WorkerGuard>>> = OnceLock::new();

#[instrument(level = "error", skip_all)]
pub fn init(app: &AppHandle) -> eyre::Result<()> {
    // 同一进程里重复跑 setup（Activity 重建等）时不能再装一次 subscriber，记一条 warn 继续
    if INITIALIZED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        tracing::warn!("日志系统已初始化过，跳过重复初始化");
        return Ok(());
    }

    let lib_module_path = module_path!();
    let lib_target = lib_module_path.split("::").next().ok_or_eyre(format!(
        "解析lib_target失败: lib_module_path={lib_module_path}"
    ))?;
    // 过滤掉来自其他库的日志
    let target_filter = Targets::new().with_target(lib_target, Level::TRACE);
    // 文件日志不可用时仍初始化控制台和界面事件，保留原配置供下次启动重试。
    let (file_layer, guard) = create_file_layer(app).unwrap_or_else(|err| {
        let _ = writeln!(std::io::stderr(), "本次启动跳过文件日志: {err:#}");
        (Box::new(tracing_subscriber::layer::Identity::new()), None)
    });
    let (reloadable_file_layer, reload_handle) = tracing_subscriber::reload::Layer::new(file_layer);
    // 输出到控制台
    let console_layer = layer()
        .with_writer(std::io::stdout)
        .with_timer(LocalTime::rfc_3339())
        .with_file(true)
        .with_line_number(true)
        .pretty();
    // 发送到前端
    let log_event_factory = LogEventWriterFactory { app: app.clone() };
    let log_event_layer = layer()
        .with_writer(log_event_factory)
        .with_timer(LocalTime::rfc_3339())
        .with_file(true)
        .with_line_number(true)
        .json()
        // 前端只对 ERROR 弹通知，级别低的一路发过去只会白刷事件；文件和控制台仍是全量
        .with_filter(target_filter.clone().and(filter_fn(|metadata| {
            metadata.module_path() != Some(lib_module_path) && *metadata.level() <= Level::WARN
        })));

    Registry::default()
        .with(target_filter)
        .with(reloadable_file_layer)
        .with(console_layer)
        .with(log_event_layer)
        .with(ErrorLayer::new(JsonFields::default()))
        .init();

    GUARD.get_or_init(|| parking_lot::Mutex::new(guard));
    RELOAD_FN.get_or_init(move || {
        let app = app.clone();
        Box::new(move || {
            let (file_layer, guard) = create_file_layer(&app)?;
            reload_handle.reload(file_layer).wrap_err("reload失败")?;
            *GUARD.get().ok_or_eyre("GUARD未初始化")?.lock() = guard;
            Ok(())
        })
    });
    tauri::async_runtime::spawn(file_log_watcher(app.clone()));

    Ok(())
}

#[instrument(level = "error", skip_all)]
pub fn reload_file_logger() -> eyre::Result<()> {
    RELOAD_FN.get().ok_or_eyre("RELOAD_FN未初始化")?()
}

#[instrument(level = "error", skip_all)]
pub fn disable_file_logger() -> eyre::Result<()> {
    if let Some(guard) = GUARD.get().ok_or_eyre("GUARD未初始化")?.lock().take() {
        drop(guard);
    }
    Ok(())
}

#[instrument(level = "error", skip_all)]
fn create_file_layer<S>(
    app: &AppHandle,
) -> eyre::Result<(Box<dyn Layer<S> + Send + Sync>, Option<WorkerGuard>)>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let enable_file_logger = app.get_config().read().enable_file_logger;
    // 如果不启用文件日志，则返回一个占位用的sink layer，不创建也不输出日志文件
    if !enable_file_logger {
        let sink_layer = layer()
            .with_writer(std::io::sink)
            .with_timer(LocalTime::rfc_3339())
            .with_ansi(false)
            .with_file(true)
            .with_line_number(true)
            .json();
        return Ok((Box::new(sink_layer), None));
    }
    let logs_dir = logs_dir(app).wrap_err("获取日志目录失败")?;
    let file_appender = RollingFileAppender::builder()
        .filename_prefix("jmcomic-shelf")
        .filename_suffix("log")
        .rotation(Rotation::DAILY)
        .build(&logs_dir)
        .wrap_err("创建RollingFileAppender失败")?;
    let (non_blocking_appender, guard) = tracing_appender::non_blocking(file_appender);
    let file_layer = layer()
        .with_writer(non_blocking_appender)
        .with_timer(LocalTime::rfc_3339())
        .with_ansi(false)
        .with_file(true)
        .with_line_number(true)
        .json();
    Ok((Box::new(file_layer), Some(guard)))
}

#[instrument(level = "error", skip_all)]
async fn file_log_watcher(app: AppHandle) {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    let event_handler_span = tracing::error_span!("file_log_watcher_event_handler");

    let event_handler = move |res| {
        let send_event_task = async {
            if let Err(err) = sender.send(res).await.map_err(eyre::Report::from) {
                let err_title = "发送日志文件watcher事件失败";
                let message = err.to_message();
                tracing::error!(err_title, message);
            }
        };

        tauri::async_runtime::block_on(send_event_task.instrument(event_handler_span.clone()));
    };

    let mut watcher = match RecommendedWatcher::new(event_handler, notify::Config::default())
        .map_err(eyre::Report::from)
    {
        Ok(watcher) => watcher,
        Err(err) => {
            let err_title = "创建日志文件watcher失败";
            let message = err.to_message();
            tracing::error!(err_title, message);
            return;
        }
    };

    let logs_dir = match logs_dir(&app) {
        Ok(logs_dir) => logs_dir,
        Err(err) => {
            let err_title = "日志文件watcher获取日志目录失败";
            let message = err.to_message();
            tracing::error!(err_title, message);
            return;
        }
    };

    if let Err(err) = std::fs::create_dir_all(&logs_dir) {
        let err_title = "创建日志目录失败";
        let message = eyre::Report::from(err).to_message();
        tracing::error!(err_title, message);
        return;
    }

    if let Err(err) = watcher
        .watch(&logs_dir, notify::RecursiveMode::NonRecursive)
        .map_err(eyre::Report::from)
    {
        let err_title = "日志文件watcher监听日志目录失败";
        let message = err.to_message();
        tracing::error!(err_title, message);
        return;
    }

    while let Some(res) = receiver.recv().await {
        match res.map_err(eyre::Report::from) {
            Ok(event) => {
                if let notify::EventKind::Remove(_) = event.kind {
                    if let Err(err) = reload_file_logger() {
                        let err_title = "重置日志文件失败";
                        let message = err.to_message();
                        tracing::error!(err_title, message);
                    }
                }
            }
            Err(err) => {
                let err_title = "接收日志文件watcher事件失败";
                let message = err.to_message();
                tracing::error!(err_title, message);
            }
        }
    }
}

#[instrument(level = "error", skip_all)]
pub fn logs_dir(app: &AppHandle) -> eyre::Result<std::path::PathBuf> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .wrap_err("获取app_data_dir目录失败")?;
    Ok(app_data_dir.join("日志"))
}
