//! 小说列表、详情、章节与搜索。

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use tracing::instrument;

use super::{ApiPath, JmClient};
use crate::types::{NovelChapter, NovelDetail, NovelPage};

impl JmClient {
    /// 小说列表：`o` 是排序（"mr" = 最近更新），`page` 从 1 开始
    #[instrument(level = "error", skip_all, fields(order = o, page = page))]
    pub async fn get_novel_list(&self, o: &str, page: i64) -> eyre::Result<NovelPage> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let query = json!({
            "o": o,
            "page": page,
            "t": ts,
        });
        // 发送获取小说列表请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::Novels,
            Some(query),
            None,
            "获取小说列表失败",
            "将解密后的数据解析为NovelPage",
        )
        .await
    }

    #[instrument(level = "error", skip_all, fields(nid = nid))]
    pub async fn get_novel_detail(&self, nid: &str) -> eyre::Result<NovelDetail> {
        let query = json!({"nid": nid});
        // 发送获取小说详情请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::Novel,
            Some(query),
            None,
            "获取小说详情失败",
            "将解密后的数据解析为NovelDetail",
        )
        .await
    }

    /// 小说章节正文：`content` 是 HTML，原样交给前端
    #[instrument(level = "error", skip_all, fields(ncid = ncid, lang = lang))]
    pub async fn get_novel_chapter(&self, ncid: &str, lang: &str) -> eyre::Result<NovelChapter> {
        let query = json!({
            "ncid": ncid,
            "lang": lang,
        });
        // 发送获取小说章节请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::NovelChapters,
            Some(query),
            None,
            "获取小说章节失败",
            "将解密后的数据解析为NovelChapter",
        )
        .await
    }

    #[instrument(level = "error", skip_all, fields(search_query = query))]
    pub async fn search_novels(&self, query: &str) -> eyre::Result<NovelPage> {
        let params = json!({"search_query": query});
        // 发送搜索小说请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::SearchNovels,
            Some(params),
            None,
            "搜索小说失败",
            "将解密后的数据解析为NovelPage",
        )
        .await
    }
}
