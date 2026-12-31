//! API 请求发送、冷启动线路竞速、失败重试与换线。

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eyre::{eyre, WrapErr};
use parking_lot::RwLock;
use reqwest::StatusCode;
use reqwest_middleware::ClientWithMiddleware;

use super::{ApiPath, JmClient, APP_TOKEN_SECRET, APP_TOKEN_SECRET_2, APP_VERSION, USER_AGENT};
use crate::extensions::AppHandleExt;
use crate::responses::JmResp;
use crate::{lines, utils};

/// 拼一次 API 请求（顺序发送与冷启动抢跑共用同一套 token / UA）
fn build_api_request(
    client: &ClientWithMiddleware,
    api_domain: &str,
    method: &reqwest::Method,
    path: ApiPath,
    query: Option<&serde_json::Value>,
    ts: u64,
) -> reqwest_middleware::RequestBuilder {
    let tokenparam = format!("{ts},{APP_VERSION}");
    let token = if path == ApiPath::GetScrambleId {
        utils::md5_hex(&format!("{ts}{APP_TOKEN_SECRET_2}"))
    } else {
        utils::md5_hex(&format!("{ts}{APP_TOKEN_SECRET}"))
    };
    client
        .request(method.clone(), format!("https://{api_domain}{}", path.as_str()).as_str())
        .header("token", token)
        .header("tokenparam", tokenparam)
        .header(
            "user-agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36",
        )
        .query(&query)
}

/// 快速失败的上限：从发出到出错超过这个时间，说明线路是慢/死的，
/// 重试只会再等一遍，不如直接换线
const FAST_FAIL_MS: u128 = 500;

/// 同线路快速重试前的间隔：给服务端的瞬时故障一点恢复时间
const FAST_RETRY_DELAY: Duration = Duration::from_millis(400);
/// 所有线路都失败后的最后一次同线路尝试（仅 GET、仅慢失败）
const LAST_RESORT_RETRY_DELAY: Duration = Duration::from_millis(600);

/// 同一请求最多原地重试一次。慢失败时优先换线，最后一条线路才原地重试。
fn retry_delay(
    method: &reqwest::Method,
    elapsed_ms: u128,
    already_retried: bool,
    last_candidate: bool,
) -> Option<Duration> {
    if method != reqwest::Method::GET || already_retried {
        return None;
    }
    if elapsed_ms < FAST_FAIL_MS {
        Some(FAST_RETRY_DELAY)
    } else if last_candidate {
        Some(LAST_RESORT_RETRY_DELAY)
    } else {
        None
    }
}

/// 一条线路上的一次尝试：成功、连接层失败、或「连上了但这次不能算成功」（5xx / 非 JSON）
enum Attempt {
    Ok {
        status: StatusCode,
        body: String,
    },
    /// 连接 / TLS / 超时 / 读 body 失败
    Transport(eyre::Report),
    /// 5xx，或该是 JSON 却不是 JSON：响应原样带着，最后一条线路要交回上层
    Unusable {
        reason: &'static str,
        status: StatusCode,
        body: String,
    },
}

impl Attempt {
    /// 失败原因（成功返回 None）：transport / http5xx / parse，也是重试日志的 reason 字段
    fn failure_reason(&self) -> Option<&'static str> {
        match self {
            Attempt::Ok { .. } => None,
            Attempt::Transport(_) => Some("transport"),
            Attempt::Unusable { reason, .. } => Some(*reason),
        }
    }

    /// 失败详情：只进日志与诊断，不进用户文案
    fn failure_detail(&self) -> String {
        match self {
            Attempt::Ok { .. } => String::new(),
            Attempt::Transport(err) => format!("{err}"),
            Attempt::Unusable { status, body, .. } => {
                let brief: String = body.chars().take(200).collect();
                format!("status {status} body={brief}")
            }
        }
    }
}

/// 记录一次同线路重试（zone=retry 便于事后统计瞬时故障）
/// - attempt = 2：这是这条线路上的第 2 次尝试，也是整个请求唯一允许的一次重试
fn log_retry(domain: &str, elapsed_ms: u128, reason: &str, detail: &str) {
    tracing::warn!(
        zone = "retry",
        attempt = 2,
        elapsed_ms = elapsed_ms as u64,
        reason,
        domain = %domain,
        message = %detail,
        "API 请求快速失败，同线路再试一次"
    );
}

/// 记录一次换线前的线路失败（原来的日志格式，补上 reason 便于统计）
fn log_line_failed(domain: &str, elapsed_ms: u128, reason: &str, detail: &str) {
    tracing::warn!(
        domain = %domain,
        reason,
        elapsed_ms = elapsed_ms as u64,
        message = %detail,
        "API 线路失败，自动换下一条线路重试"
    );
}

/// 冷启动抢跑：还没有已知可用线路时，候选线路并发发出同一个请求，
/// - `check_json` 为真时，body 解析不成 JmResp 也算这条线路没成功：抢跑不能把服务端的错误页当结果
async fn race_cold_start(
    client: Arc<RwLock<ClientWithMiddleware>>,
    candidates: Vec<String>,
    method: reqwest::Method,
    path: ApiPath,
    query: Option<serde_json::Value>,
    form: Option<serde_json::Value>,
    ts: u64,
    check_json: bool,
) -> Option<(String, StatusCode, String)> {
    let mut tasks = tokio::task::JoinSet::new();
    for domain in candidates {
        let client = client.clone();
        let method = method.clone();
        let query = query.clone();
        let form = form.clone();
        tasks.spawn(async move {
            let client = client.read().clone();
            let request = build_api_request(&client, &domain, &method, path, query.as_ref(), ts);
            let request = match &form {
                Some(payload) => request.form(&payload),
                None => request,
            };
            let response = match request.send().await {
                Ok(response) => response,
                Err(err) => return Err((domain, format!("{err}"))),
            };
            let status = response.status();
            if status.is_server_error() {
                return Err((domain, format!("status {status}")));
            }
            let body = match response.text().await {
                Ok(body) => body,
                Err(err) => return Err((domain, format!("读取响应失败: {err}"))),
            };
            if check_json
                && status == StatusCode::OK
                && serde_json::from_str::<JmResp>(&body).is_err()
            {
                return Err((domain, "响应不是接口数据".to_string()));
            }
            Ok((domain, status, body))
        });
    }
    while let Some(joined) = tasks.join_next().await {
        match joined {
            Ok(Ok((domain, status, body))) => {
                tasks.abort_all();
                return Some((domain, status, body));
            }
            Ok(Err((domain, _message))) => {
                lines::mark_api_line_failed(&domain);
            }
            Err(err) => tracing::debug!(%err, "线路探测任务异常"),
        }
    }
    None
}

impl JmClient {
    pub(super) fn api_domain(&self) -> String {
        let configured = self.app.get_config().read().get_api_domain();
        lines::active_api_domain(&configured)
    }

    /// 发请求并把 body 读出来；连接失败 / TLS 失败 / 超时 / 5xx 时按候选顺序自动换线（最多 3 条），
    /// 全部失败才报错。登录态按域名隔离，换到新线路后没登录态就用保存的账号重登。
    ///
    /// 只有 GET 可在同一线路重试（见 retry_delay）。评论提交单独走 jm_request_once。
    ///
    /// - expect_json：接口是否该返回 JSON。是的话，GET 的非 JSON body 也算本次尝试失败
    ///   （服务端这次回的是它自己的错误页，典型瞬时故障，重试一次往往就好了）。
    ///   POST 不做这个判定：不能因为响应看不懂就换线重发，那条请求可能已经提交成功了
    /// - 返回 (状态码, body)：各接口按自己的规则解释 body
    pub(super) async fn jm_request(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        query: Option<serde_json::Value>,
        form: Option<serde_json::Value>,
        ts: u64,
        expect_json: bool,
    ) -> eyre::Result<(StatusCode, String)> {
        let mut candidates = lines::api_line_candidates(&self.api_domain());
        // 「同线路快速重试」整个请求只有一次预算，用完就只剩换线
        let mut retried = false;
        // 只有 GET 才把「不是 JSON」当成这次尝试失败：POST 重发可能造成重复提交
        let check_json = expect_json && method == reqwest::Method::GET;

        // 只有 GET 能抢跑：同一条 POST 并发发到多条线路会被服务端执行两次
        // （收藏被反切回来、重复签到就是这条路径），POST 仍然按顺序换线
        if !lines::has_active_api_line() && candidates.len() > 1 && method == reqwest::Method::GET {
            if let Some((domain, status, body)) = race_cold_start(
                self.api_client.clone(),
                candidates.clone(),
                method.clone(),
                path,
                query.clone(),
                form.clone(),
                ts,
                check_json,
            )
            .await
            {
                lines::mark_api_line_ok_and_persist(&self.app, &domain);
                return Ok((status, body));
            }
            // 抢跑期间有线路被记成失败：重新取一次候选，失败的会被熔断窗口跳过
            candidates = lines::api_line_candidates(&self.api_domain());
        }

        'lines: for (index, domain) in candidates.iter().enumerate() {
            let generation = self.session_generation.load(Ordering::Relaxed);
            if index > 0 && !self.cookie_store.has_session(domain) {
                // 新域名上还没有登录态：走同一套重登逻辑（含冷却），没存密码就只做匿名请求
                self.relogin(generation, domain).await;
            }

            let last_candidate = index + 1 == candidates.len();
            let (status, body) = loop {
                // 用单调时钟量「从发出到出错」的耗时：这是判定快速失败的依据
                let attempt_started = Instant::now();
                let attempt = self
                    .attempt_on_domain(
                        domain,
                        &method,
                        path,
                        query.as_ref(),
                        form.as_ref(),
                        ts,
                        check_json,
                    )
                    .await;
                let elapsed_ms = attempt_started.elapsed().as_millis();

                if let Some(reason) = attempt.failure_reason() {
                    let detail = attempt.failure_detail();
                    if let Some(delay) = retry_delay(&method, elapsed_ms, retried, last_candidate) {
                        retried = true;
                        log_retry(domain, elapsed_ms, reason, &detail);
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    // 慢失败 / POST / 已经重试过：走原来的换线逻辑
                    lines::mark_api_line_failed(domain);
                    log_line_failed(domain, elapsed_ms, reason, &detail);
                    if last_candidate {
                        // 没有下一条线路可换了：连接层错误原样返回，5xx / 非 JSON 的响应
                        // 也原样交给上层，由它按状态码给出错误文案
                        return match attempt {
                            Attempt::Transport(err) => Err(err),
                            Attempt::Unusable { status, body, .. } => Ok((status, body)),
                            Attempt::Ok { .. } => unreachable!("失败分支不可能是 Attempt::Ok"),
                        };
                    }
                    continue 'lines;
                }

                let (status, body) = match attempt {
                    Attempt::Ok { status, body } => (status, body),
                    _ => unreachable!("成功分支只可能是 Attempt::Ok"),
                };
                // 这条线路能连通，记下来（并落盘，下次冷启动先用它）
                lines::mark_api_line_ok_and_persist(&self.app, domain);
                break (status, body);
            };

            if status == StatusCode::UNAUTHORIZED && self.relogin(generation, domain).await {
                return self
                    .send_and_read(domain, &method, path, query.as_ref(), form.as_ref(), ts)
                    .await;
            }

            return Ok((status, body));
        }

        Err(eyre!("API 线路全部失败"))
    }

    pub(super) async fn send_on_domain(
        &self,
        api_domain: &str,
        method: &reqwest::Method,
        path: ApiPath,
        query: Option<&serde_json::Value>,
        form: Option<&serde_json::Value>,
        ts: u64,
    ) -> eyre::Result<reqwest::Response> {
        let request =
            build_api_request(&self.api_client.read(), api_domain, method, path, query, ts);

        let http_resp = match form {
            Some(payload) => request.query(&query).form(payload).send().await,
            None => request.query(&query).send().await,
        }
        .map_err(|e| {
            if e.is_timeout() {
                eyre::Report::from(e).wrap_err("连接超时，请使用代理或换条线路重试")
            } else {
                eyre::Report::from(e)
            }
        })?;

        Ok(http_resp)
    }

    /// 在指定线路上发一次请求并读出 body（不做重试 / 换线判定）
    async fn send_and_read(
        &self,
        api_domain: &str,
        method: &reqwest::Method,
        path: ApiPath,
        query: Option<&serde_json::Value>,
        form: Option<&serde_json::Value>,
        ts: u64,
    ) -> eyre::Result<(StatusCode, String)> {
        let http_resp = self
            .send_on_domain(api_domain, method, path, query, form, ts)
            .await?;
        let status = http_resp.status();
        let body = http_resp.text().await.wrap_err("读取响应内容失败")?;
        Ok((status, body))
    }

    /// 在一条线路上发一次请求：连接 + 读 body，JSON 接口再校验 body 能不能解析。
    /// 不重试、不换线，只把这次尝试的结果分好类交给 jm_request
    async fn attempt_on_domain(
        &self,
        api_domain: &str,
        method: &reqwest::Method,
        path: ApiPath,
        query: Option<&serde_json::Value>,
        form: Option<&serde_json::Value>,
        ts: u64,
        check_json: bool,
    ) -> Attempt {
        let (status, body) = match self
            .send_and_read(api_domain, method, path, query, form, ts)
            .await
        {
            Ok(response) => response,
            Err(err) => return Attempt::Transport(err),
        };
        if status.is_server_error() {
            return Attempt::Unusable {
                reason: "http5xx",
                status,
                body,
            };
        }
        if check_json && status == StatusCode::OK && serde_json::from_str::<JmResp>(&body).is_err()
        {
            // 服务端这次回的是它自己的错误页 / 纯文本：完整原文进日志，用户只看一句人话
            tracing::warn!(status = %status, body = %body, "接口返回的不是 JSON，按瞬时故障处理");
            return Attempt::Unusable {
                reason: "parse",
                status,
                body,
            };
        }
        Attempt::Ok { status, body }
    }

    /// 获取接口文本：GetScrambleId 返回的是 HTML 模板，不能按 JSON 校验
    pub(super) async fn jm_get(
        &self,
        path: ApiPath,
        query: Option<serde_json::Value>,
        ts: u64,
    ) -> eyre::Result<(StatusCode, String)> {
        self.jm_request(reqwest::Method::GET, path, query, None, ts, false)
            .await
    }

    pub(super) async fn jm_request_once(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        form: Option<serde_json::Value>,
        ts: u64,
    ) -> eyre::Result<(StatusCode, String)> {
        let domain = self.api_domain();
        let generation = self.session_generation.load(Ordering::Relaxed);
        if !self.cookie_store.has_session(&domain) {
            self.relogin(generation, &domain).await;
        }

        let attempt_started = Instant::now();
        match self
            .attempt_on_domain(&domain, &method, path, None, form.as_ref(), ts, true)
            .await
        {
            Attempt::Ok { status, body } => Ok((status, body)),
            Attempt::Unusable { status, body, .. } => Ok((status, body)),
            Attempt::Transport(err) => {
                tracing::warn!(
                    domain = %domain,
                    elapsed_ms = attempt_started.elapsed().as_millis(),
                    reason = %err,
                    "评论提交失败（不换线重发）",
                );
                Err(err)
            }
        }
    }
}

/// 轻量探测某条 API 线路：请求一次 `/categories`，返回耗时
pub async fn probe_api_domain(client: &reqwest::Client, domain: &str) -> eyre::Result<Duration> {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let token = utils::md5_hex(&format!("{ts}{APP_TOKEN_SECRET}"));
    let tokenparam = format!("{ts},{APP_VERSION}");

    let start = Instant::now();
    let http_resp = client
        .get(format!(
            "https://{domain}{}",
            ApiPath::GetCategories.as_str()
        ))
        .header("token", token)
        .header("tokenparam", tokenparam)
        .header("user-agent", USER_AGENT)
        .send()
        .await?;
    let status = http_resp.status();
    let body = http_resp.text().await?;
    let elapsed = start.elapsed();

    if status != StatusCode::OK {
        return Err(eyre!("状态码 {status}"));
    }
    let jm_resp = serde_json::from_str::<JmResp>(&body).wrap_err("返回内容不是禁漫接口的响应")?;
    if jm_resp.code != 200 {
        return Err(eyre!("接口返回 code={}", jm_resp.code));
    }

    Ok(elapsed)
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    use reqwest::Method;

    #[test]
    fn fast_get_failure_should_retry_once() {
        for last in [false, true] {
            for ms in [0, 499] {
                assert_eq!(
                    retry_delay(&Method::GET, ms, false, last),
                    Some(FAST_RETRY_DELAY)
                );
            }
        }
    }

    #[test]
    fn slow_get_only_retries_on_last_candidate() {
        for ms in [500, 3000] {
            assert_eq!(retry_delay(&Method::GET, ms, false, false), None);
            assert_eq!(
                retry_delay(&Method::GET, ms, false, true),
                Some(LAST_RESORT_RETRY_DELAY)
            );
        }
    }

    #[test]
    fn post_and_retried_requests_never_retry_in_place() {
        for last in [false, true] {
            for ms in [10, 500, 3000] {
                assert_eq!(retry_delay(&Method::POST, ms, false, last), None);
                assert_eq!(retry_delay(&Method::GET, ms, true, last), None);
            }
        }
    }
}
