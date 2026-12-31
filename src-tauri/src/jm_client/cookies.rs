//! 按域名保存登录态，合并游客 Cookie 并持久化。

use std::collections::HashMap;

use parking_lot::RwLock;
use reqwest::cookie::{CookieStore, Jar};
use reqwest::header::{HeaderValue, SET_COOKIE};
use reqwest::Url;
use tauri::AppHandle;

/// 登录态 AVS 自己拿着，其余 cookie 交给 reqwest 的 jar
/// - 禁漫对任何未登录请求都会下发一个游客 AVS，名字、域、路径跟登录态完全一样，
///   取 cookie 时直接盖掉 jar 里的那份，游客 AVS 就顶不掉了
pub(super) struct SessionCookieStore {
    jar: Jar,
    /// 域名 -> 登录态 AVS；没有记录表示该域名还没登录
    sessions: RwLock<HashMap<String, String>>,
    /// 用来把登录态落盘；没有 AppHandle（测试）时只在内存里
    app: Option<AppHandle>,
}

/// 从 cookie 串里取 AVS 值（形如 "AVS=xxx; other=y"）
fn parse_avs(text: &str) -> Option<String> {
    for part in text.split(';') {
        let mut pair = part.trim().splitn(2, '=');
        let name = pair.next().unwrap_or_default();
        let value = pair.next().unwrap_or_default();
        if name.eq_ignore_ascii_case("AVS") && !value.is_empty() {
            return Some(value.to_string());
        }
    }
    None
}

fn session_domain_key(domain: &str) -> String {
    domain
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

impl SessionCookieStore {
    /// 建存储时先把上次的登录态读回来，七天没启动过会在 session::load 里作废
    pub(super) fn new(app: Option<AppHandle>) -> Self {
        let restored = app.as_ref().and_then(crate::session::load);
        let jar = Jar::default();
        let mut sessions = std::collections::HashMap::new();
        // 只存 AVS 服务端不认，剩下的 cookie 也要一起放回 jar 里
        if let Some(restored) = &restored {
            for (domain, cookies) in &restored.cookies {
                if let Ok(url) = Url::parse(&format!("https://{domain}/")) {
                    for cookie in cookies.split(';') {
                        jar.add_cookie_str(cookie.trim(), &url);
                    }
                }
                // 旧文件只存了 cookie 没存 AVS 时，从 cookie 串里补出来
                if let Some(avs) = parse_avs(cookies) {
                    sessions.insert(domain.clone(), avs);
                }
            }
            sessions.extend(restored.sessions.clone());
        }
        Self {
            jar,
            sessions: RwLock::new(sessions),
            app,
        }
    }

    /// 从 jar 里把该域名的 AVS 捞出来：登录响应的头偶尔抓不到，但 Set-Cookie 一定进了 jar
    pub(super) fn avs_from_jar(&self, domain: &str) -> Option<String> {
        let url = Url::parse(&format!("https://{}/", session_domain_key(domain))).ok()?;
        let header = self.jar.cookies(&url)?;
        parse_avs(header.to_str().ok()?)
    }

    pub(super) fn set_session(&self, domain: &str, avs: String) {
        self.sessions
            .write()
            .insert(session_domain_key(domain), avs);
        self.persist(None);
    }

    /// 退出登录：丢掉所有域名的登录态 AVS，之后的请求退回游客身份
    pub(super) fn clear_session(&self) {
        self.sessions.write().clear();
        if let Some(app) = &self.app {
            crate::session::clear(app);
        }
    }

    /// 把当前登录态写回磁盘（保存失败只记日志）
    /// extra_domain：登录成功但没拿到 AVS 头时，jar 里其实已经有 cookie，也要存下来
    pub(super) fn persist(&self, extra_domain: Option<&str>) {
        let Some(app) = &self.app else {
            return;
        };
        let sessions = self.sessions.read().clone();
        let mut domains: Vec<String> = sessions.keys().cloned().collect();
        if let Some(domain) = extra_domain {
            let key = session_domain_key(domain);
            if !domains.contains(&key) {
                domains.push(key);
            }
        }
        let mut cookies = HashMap::new();
        for domain in &domains {
            if let Ok(url) = Url::parse(&format!("https://{domain}/")) {
                if let Some(value) = self.jar.cookies(&url) {
                    if let Ok(text) = value.to_str() {
                        cookies.insert(domain.clone(), text.to_string());
                    }
                }
            }
        }
        crate::session::save(app, &sessions, &cookies);
    }

    /// 这个域名上有没有登录态
    pub(super) fn has_session(&self, domain: &str) -> bool {
        self.sessions
            .read()
            .contains_key(&session_domain_key(domain))
    }
}

/// 拼请求要带的 cookie：jar 里的原样保留，只把当前域名登录态的 AVS 换上去
fn cookies_text(
    jar: &Jar,
    sessions: &RwLock<HashMap<String, String>>,
    url: &Url,
) -> Option<String> {
    let jar_cookies = jar
        .cookies(url)
        .and_then(|value| value.to_str().ok().map(str::to_string));
    let session_avs = url
        .host_str()
        .and_then(|host| sessions.read().get(&session_domain_key(host)).cloned());
    let Some(avs) = session_avs else {
        return jar_cookies;
    };

    let mut parts = jar_cookies
        .map(|text| {
            text.split("; ")
                .filter(|part| !part.starts_with("AVS="))
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    parts.push(format!("AVS={avs}"));
    Some(parts.join("; "))
}

impl CookieStore for SessionCookieStore {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        self.jar.set_cookies(cookie_headers, url);
    }

    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        HeaderValue::from_str(&cookies_text(&self.jar, &self.sessions, url)?).ok()
    }
}

/// 从 /login 的响应头里取出登录态 AVS；拿不到就返回 None，后面还是走 jar
pub(super) fn extract_session_avs(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|text| {
            let (name, rest) = text.split_once('=')?;
            if !name.trim().eq_ignore_ascii_case("AVS") {
                return None;
            }
            let avs = rest.split(';').next()?.trim();
            (!avs.is_empty()).then(|| avs.to_string())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_domain_key_should_strip_scheme_and_port() {
        assert_eq!(
            session_domain_key("https://WWW.CDNBEA.NET:443"),
            "www.cdnbea.net"
        );
        assert_eq!(session_domain_key(" www.cdnhjk.net "), "www.cdnhjk.net");
    }

    #[test]
    fn login_cookie_only_replaces_guest_cookie_for_its_domain() {
        let jar = Jar::default();
        let sessions = RwLock::new(HashMap::from([(
            "api.example.test".to_owned(),
            "active".to_owned(),
        )]));
        let url = Url::parse("https://api.example.test/").unwrap();
        jar.add_cookie_str("AVS=guest", &url);
        jar.add_cookie_str("theme=dark", &url);
        let header = cookies_text(&jar, &sessions, &url).unwrap();
        assert_eq!(parse_avs(&header).as_deref(), Some("active"));
        assert!(!header.contains("guest"));
        assert!(header.contains("theme=dark"));
        let other = Url::parse("https://other.example.test/").unwrap();
        assert!(cookies_text(&jar, &sessions, &other).is_none());
        sessions.write().clear();
        assert_eq!(
            parse_avs(&cookies_text(&jar, &sessions, &url).unwrap()).as_deref(),
            Some("guest")
        );
    }
}
