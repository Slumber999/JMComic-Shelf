//! HTTP 客户端构建、代理设置和运行时重载。

use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Duration;

use eyre::WrapErr;
use parking_lot::RwLock;
use reqwest_middleware::ClientWithMiddleware;
use reqwest_retry::policies::ExponentialBackoff;
use reqwest_retry::RetryTransientMiddleware;
use tauri::AppHandle;

use super::{JmClient, SessionCookieStore};
use crate::config::Config;
use crate::extensions::AppHandleExt;
use crate::types::ProxyMode;

impl JmClient {
    /// 保证应用永远能启动
    pub fn new(app: AppHandle) -> Self {
        // 带了 app，登录态才能落盘、下次启动直接恢复
        let cookie_store = Arc::new(SessionCookieStore::new(Some(app.clone())));
        let api_client = Arc::new(RwLock::new(create_api_client_or_direct(
            &app,
            &cookie_store,
        )));
        let img_client = Arc::new(RwLock::new(create_img_client_or_direct(&app)));

        Self {
            app,
            api_client,
            cookie_store,
            img_client,
            relogin_lock: Arc::new(tokio::sync::Mutex::new(())),
            session_generation: Arc::new(AtomicU64::new(0)),
            last_relogin_failure: Arc::new(RwLock::new(None)),
        }
    }

    /// 重新加载网络客户端（改了代理之后调用）
    pub fn reload_client(&self) -> eyre::Result<()> {
        let api_client = create_api_client(&self.app, &self.cookie_store)?;
        let img_client = create_img_client(&self.app)?;

        *self.api_client.write() = api_client;
        *self.img_client.write() = img_client;
        Ok(())
    }
}

/// 代理配置校验（只检查地址格式，不测连通性）
/// - 保存配置前先调这个：代理非法就不要写进配置文件，
pub fn validate_proxy_settings(
    proxy_mode: &ProxyMode,
    proxy_host: &str,
    proxy_port: u16,
) -> eyre::Result<()> {
    if *proxy_mode != ProxyMode::Custom {
        return Ok(());
    }
    let proxy_url = format!("http://{proxy_host}:{proxy_port}");
    reqwest::Proxy::all(&proxy_url).wrap_err(format!("代理地址`{proxy_url}`不合法"))?;
    Ok(())
}

/// 按配置给客户端挂代理（API / 图片 / 测速三处建客户端共用这一份）
pub(crate) fn apply_proxy(
    builder: reqwest::ClientBuilder,
    config: &Config,
) -> eyre::Result<reqwest::ClientBuilder> {
    let builder = match config.proxy_mode {
        ProxyMode::System => builder,
        ProxyMode::NoProxy => builder.no_proxy(),
        ProxyMode::Custom => {
            let proxy_url = format!("http://{}:{}", config.proxy_host, config.proxy_port);
            let proxy =
                reqwest::Proxy::all(&proxy_url).wrap_err(format!("代理地址`{proxy_url}`不合法"))?;
            builder.proxy(proxy)
        }
    };
    Ok(builder)
}

fn create_api_client_with_config(
    config: &Config,
    cookie_store: &Arc<SessionCookieStore>,
) -> eyre::Result<ClientWithMiddleware> {
    let builder = apply_proxy(
        reqwest::ClientBuilder::new().cookie_provider(cookie_store.clone()),
        config,
    )?
    // 冷启动第一条请求别干等：连不上 / 首包迟迟不回就尽快换下一条线路
    .connect_timeout(Duration::from_millis(1200))
    .timeout(Duration::from_secs(3));

    let client = builder
        .build()
        .wrap_err("创建 API 客户端失败（请检查代理设置）")?;

    Ok(reqwest_middleware::ClientBuilder::new(client).build())
}

fn create_img_client_with_config(config: &Config) -> eyre::Result<ClientWithMiddleware> {
    // 图片/章节页体积大：不设整体超时，只限制建连，死线路仍能尽快换下一条
    let builder = apply_proxy(
        reqwest::ClientBuilder::new().connect_timeout(Duration::from_secs(10)),
        config,
    )?;
    let retry_policy = ExponentialBackoff::builder().build_with_max_retries(2);

    let client = builder
        .build()
        .wrap_err("创建图片客户端失败（请检查代理设置）")?;

    Ok(reqwest_middleware::ClientBuilder::new(client)
        .with(RetryTransientMiddleware::new_with_policy(retry_policy))
        .build())
}

fn create_api_client(
    app: &AppHandle,
    cookie_store: &Arc<SessionCookieStore>,
) -> eyre::Result<ClientWithMiddleware> {
    let config = app.get_config().read().clone();
    create_api_client_with_config(&config, cookie_store)
}

fn create_img_client(app: &AppHandle) -> eyre::Result<ClientWithMiddleware> {
    let config = app.get_config().read().clone();
    create_img_client_with_config(&config)
}

/// 也绝不能让应用起不来 —— 先按配置建一次，失败就关掉代理重试，再失败就用裸客户端
/// - `kind` 只用于日志文案（API / 图片），`build` 决定用哪套重试策略和 cookie 来源
fn create_client_or_direct<F>(app: &AppHandle, kind: &str, build: F) -> ClientWithMiddleware
where
    F: Fn(&Config) -> eyre::Result<ClientWithMiddleware>,
{
    let config = app.get_config().read().clone();
    match build(&config) {
        Ok(client) => client,
        Err(err) => {
            tracing::error!(message = %err, "创建{}客户端失败，本次退化为直连（请检查`配置`里的代理设置）", kind);
            let mut fallback_config = config;
            fallback_config.proxy_mode = ProxyMode::NoProxy;
            build(&fallback_config).unwrap_or_else(|err| {
                tracing::error!(message = %err, "退化为直连仍然失败，使用不带重试的裸客户端");
                reqwest_middleware::ClientBuilder::new(reqwest::Client::new()).build()
            })
        }
    }
}

fn create_api_client_or_direct(
    app: &AppHandle,
    cookie_store: &Arc<SessionCookieStore>,
) -> ClientWithMiddleware {
    create_client_or_direct(app, "API", |config| {
        create_api_client_with_config(config, cookie_store)
    })
}

fn create_img_client_or_direct(app: &AppHandle) -> ClientWithMiddleware {
    create_client_or_direct(app, "图片", create_img_client_with_config)
}
