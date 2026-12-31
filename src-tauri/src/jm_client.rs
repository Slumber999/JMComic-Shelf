//! 禁漫 API 客户端。业务模块只扩展 JmClient，调用方无需关心内部模块路径。
//! client 负责构建，transport 负责发送，response 负责校验和解码，cookies 维护登录态。

use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::RwLock;
use reqwest_middleware::ClientWithMiddleware;
use tauri::AppHandle;

mod client;
mod cookies;
mod response;
mod transport;

mod account;
mod activity;
mod catalog;
mod comics;
mod comments;
mod favorite_pages;
mod favorites;
mod images;
mod novels;

pub(crate) use client::apply_proxy;
pub use client::validate_proxy_settings;
use cookies::SessionCookieStore;
pub use images::probe_image_domain;
pub use transport::probe_api_domain;

/// 默认图片线路：真正的线路选择交给 `lines` 模块，失败会自动换线路
pub const IMAGE_DOMAIN: &str = "cdn-msp2.jmapiproxy2.cc";

/// 评论一页多少条：官方接口每页固定 10 条，我们一次请求 3 页合并成 30 条
pub const COMMENT_PAGE_SIZE: i64 = 30;

const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36";

const APP_TOKEN_SECRET: &str = "18comicAPP";

const APP_TOKEN_SECRET_2: &str = "18comicAPPContent";
const APP_VERSION: &str = "2.0.13";

#[derive(Clone)]
pub struct JmClient {
    app: AppHandle,
    api_client: Arc<RwLock<ClientWithMiddleware>>,
    cookie_store: Arc<SessionCookieStore>,
    img_client: Arc<RwLock<ClientWithMiddleware>>,
    /// 重新登录的锁：并发请求同时撞到 401 时只登一次
    relogin_lock: Arc<tokio::sync::Mutex<()>>,
    /// 每成功登录一次加一：等锁的请求靠它判断别人是不是已经登好了
    session_generation: Arc<AtomicU64>,
    /// 上次自动重登失败的时间
    last_relogin_failure: Arc<RwLock<Option<Instant>>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ApiPath {
    Login,
    GetUserProfile,
    Search,
    GetComic,
    GetChapter,
    GetScrambleId,
    GetFavoriteFolder,
    FavoriteTags,
    UpdateFavoriteTags,
    GetWeeklyInfo,
    GetWeekly,
    GetSerialization,
    GetCategories,
    GetRanking,
    GetComments,
    SendComment,
    ManageFavoriteFolder,
    Novels,
    Novel,
    NovelChapters,
    SearchNovels,
    Daily,
    DailyCheck,
    WatchList,
    Notifications,
}

impl ApiPath {
    fn as_str(&self) -> &'static str {
        match self {
            // 没错，就是这么奇葩，获取用户信息也是用的/login
            // 带AVS去请求/login，就能获取用户信息，而不需要用户名密码
            // 如果AVS无效或过期，就走正常的登录流程
            ApiPath::Login | ApiPath::GetUserProfile => "/login",
            ApiPath::Search => "/search",
            ApiPath::GetComic => "/album",
            ApiPath::GetChapter => "/chapter",
            ApiPath::GetScrambleId => "/chapter_view_template",
            ApiPath::GetFavoriteFolder => "/favorite",
            ApiPath::FavoriteTags => "/tags_favorite",
            ApiPath::UpdateFavoriteTags => "/tags_favorite_update",
            ApiPath::GetWeeklyInfo => "/week",
            ApiPath::GetWeekly => "/week/filter",
            ApiPath::GetSerialization => "/serialization",
            ApiPath::GetCategories => "/categories",
            ApiPath::GetRanking => "/categories/filter/",
            ApiPath::GetComments => "/forum",
            ApiPath::SendComment => "/comment",
            ApiPath::ManageFavoriteFolder => "/favorite_folder",
            ApiPath::Novels => "/novels",
            ApiPath::Novel => "/novel",
            ApiPath::NovelChapters => "/novelchapters",
            ApiPath::SearchNovels => "/search_novels",
            ApiPath::Daily => "/daily",
            ApiPath::DailyCheck => "/daily_chk",
            ApiPath::WatchList => "/watch_list",
            // 官方 App 的信箱：GET 列表，POST 标记某条已读
            ApiPath::Notifications => "/notifications",
        }
    }
}
