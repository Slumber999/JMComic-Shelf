//! 账号登录、自动重登、个人资料与签到。

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eyre::{eyre, OptionExt, WrapErr};
use serde_json::json;
use tracing::instrument;

use super::cookies::extract_session_avs;
use super::response::decrypt_data;
use super::{ApiPath, JmClient, IMAGE_DOMAIN};
use crate::extensions::AppHandleExt;
use crate::responses::{GetUserProfileRespData, JmResp};
use crate::types::{SignInResult, SignStatus};

const RELOGIN_COOLDOWN: Duration = Duration::from_secs(60);

/// 签到接口没登录时的文案：/daily 不带 user_id、/daily_chk 没登录态都返回 `data: []`
const SIGN_NOT_LOGGED_IN: &str = "登录态无效或已过期，请重新登录";

impl JmClient {
    /// 退出登录：丢掉登录态 AVS，之后的请求退回游客身份
    #[instrument(level = "error", skip_all)]
    pub fn logout(&self) {
        self.cookie_store.clear_session();
        self.session_generation.fetch_add(1, Ordering::Relaxed);
        *self.last_relogin_failure.write() = None;
    }

    #[instrument(level = "error", skip_all)]
    pub async fn login(
        &self,
        username: &str,
        password: &str,
    ) -> eyre::Result<GetUserProfileRespData> {
        let domain = self.api_domain();
        self.login_on_domain(&domain, username, password).await
    }

    async fn login_on_domain(
        &self,
        domain: &str,
        username: &str,
        password: &str,
    ) -> eyre::Result<GetUserProfileRespData> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let form = json!({
            "username": username,
            "password": password,
        });
        let http_resp = self
            .send_on_domain(
                domain,
                &reqwest::Method::POST,
                ApiPath::Login,
                None,
                Some(&form),
                ts,
            )
            .await?;
        // 检查http响应状态码
        let status = http_resp.status();
        // 登录成功的响应头里带登录态 AVS，先把头读出来再读 body
        let session_avs = extract_session_avs(&http_resp);
        let body = http_resp.text().await?;
        if status != reqwest::StatusCode::OK {
            return Err(eyre!("使用账号密码登录失败，状态码({status})"));
        }
        // 尝试将body解析为JmResp
        let jm_resp = serde_json::from_str::<JmResp>(&body).wrap_err("解析登录响应失败")?;
        // 检查JmResp的code字段
        if jm_resp.code != 200 {
            return Err(eyre!("登录失败，响应码 {}", jm_resp.code));
        }
        // 检查JmResp的data字段
        let data = jm_resp
            .data
            .as_str()
            .ok_or_eyre("登录失败，响应数据格式不正确")?;
        // 解密data字段
        let data = decrypt_data(ts, data)?;
        // 尝试将解密后的data字段解析为GetUserProfileRespData
        let mut user_profile =
            serde_json::from_str::<GetUserProfileRespData>(&data).wrap_err("解析用户信息失败")?;
        user_profile.photo = format!("https://{IMAGE_DOMAIN}/media/users/{}", user_profile.photo);

        // 优先用响应头里的 AVS，抓不到就从 jar 里捞（Set-Cookie 一定已经进去了）
        match session_avs.or_else(|| self.cookie_store.avs_from_jar(domain)) {
            Some(avs) => self.cookie_store.set_session(domain, avs),
            None => self.cookie_store.persist(Some(domain)),
        }
        self.session_generation.fetch_add(1, Ordering::Relaxed);
        *self.last_relogin_failure.write() = None;

        Ok(user_profile)
    }

    /// 登录态失效时用配置里的账号密码重新登录一次
    /// - 登录态按域名隔离，domain 是这次要登录的线路；换线重登和 401 重登共用同一套冷却
    /// - 返回 false 表示这次没登成（没存账号密码、冷却期内、或者登录又失败了）
    pub(super) async fn relogin(&self, generation: u64, domain: &str) -> bool {
        // 等锁的这段时间里这个域名已经登好了，直接重试就行
        if self.cookie_store.has_session(domain)
            && self.session_generation.load(Ordering::Relaxed) != generation
        {
            return true;
        }
        if let Some(at) = *self.last_relogin_failure.read() {
            if at.elapsed() < RELOGIN_COOLDOWN {
                return false;
            }
        }

        let _guard = self.relogin_lock.lock().await;
        // 等锁期间别人可能刚登录失败过；拿到锁后再复查一次冷却，别接着再打一次登录接口
        if let Some(at) = *self.last_relogin_failure.read() {
            if at.elapsed() < RELOGIN_COOLDOWN {
                return false;
            }
        }
        if self.cookie_store.has_session(domain)
            && self.session_generation.load(Ordering::Relaxed) != generation
        {
            return true;
        }

        let (username, password) = {
            let config = self.app.get_config();
            let config = config.read();
            (config.username.clone(), config.password.clone())
        };
        if username.is_empty() || password.is_empty() {
            return false;
        }

        match self.login_on_domain(domain, &username, &password).await {
            Ok(_) => {
                tracing::info!(domain = %domain, "登录态已失效，已用保存的账号重新登录");
                true
            }
            Err(err) => {
                tracing::error!(message = %err, domain = %domain, "自动重新登录失败");
                *self.last_relogin_failure.write() = Some(Instant::now());
                false
            }
        }
    }

    #[instrument(level = "error", skip_all)]
    pub async fn get_user_profile(&self) -> eyre::Result<GetUserProfileRespData> {
        // 发送获取用户信息请求
        let data = self
            .request_decrypted_data(
                reqwest::Method::POST,
                ApiPath::GetUserProfile,
                None,
                None,
                "获取用户信息失败",
                Some("获取用户信息失败，Cookie无效或已过期，请重新登录"),
            )
            .await?;
        // 尝试将解密后的data字段解析为GetUserProfileRespData
        let mut user_profile =
            serde_json::from_str::<GetUserProfileRespData>(&data).wrap_err("解析用户信息失败")?;
        user_profile.photo = format!("https://{IMAGE_DOMAIN}/media/users/{}", user_profile.photo);

        Ok(user_profile)
    }

    /// 今日签到状态：/daily 只认 user_id，登录态靠 /login（用户信息）校验
    #[instrument(level = "error", skip_all)]
    pub async fn get_sign_status(&self) -> eyre::Result<SignStatus> {
        let uid = self.get_user_profile().await?.uid;
        self.fetch_sign_status(&uid).await
    }

    /// 执行签到：官方要 user_id + daily_id，daily_id 只能先问一次签到活动
    #[instrument(level = "error", skip_all)]
    pub async fn sign_in(&self) -> eyre::Result<SignInResult> {
        let uid = self.get_user_profile().await?.uid;
        let status = self.fetch_sign_status(&uid).await?;

        let data = self
            .request_decrypted_data_with(
                reqwest::Method::POST,
                ApiPath::DailyCheck,
                None,
                Some(json!({ "user_id": uid, "daily_id": status.daily_id })),
                "签到失败",
                Some(SIGN_NOT_LOGGED_IN),
                Some(SIGN_NOT_LOGGED_IN),
            )
            .await?;
        let mut result = serde_json::from_str::<SignInResult>(&data)
            .wrap_err(format!("将解密后的data字段解析为SignInResult失败: {data}"))?;
        result.daily_id = status.daily_id;
        result.already_signed = result.msg.contains("已签到过");
        Ok(result)
    }

    /// 问一次签到活动：record 里「今天」由 SignStatus 按日期自己算
    async fn fetch_sign_status(&self, uid: &str) -> eyre::Result<SignStatus> {
        let data = self
            .request_decrypted_data_with(
                reqwest::Method::GET,
                ApiPath::Daily,
                Some(json!({ "user_id": uid })),
                None,
                "获取签到状态失败",
                Some(SIGN_NOT_LOGGED_IN),
                Some(SIGN_NOT_LOGGED_IN),
            )
            .await?;
        let mut status = serde_json::from_str::<SignStatus>(&data)
            .wrap_err(format!("将解密后的data字段解析为SignStatus失败: {data}"))?;
        status.resolve_signed_today();
        Ok(status)
    }
}
