//! 全站、用户、漫画和小说评论的分页与提交。

use std::time::Duration;

use eyre::{eyre, WrapErr};
use serde_json::json;
use tracing::instrument;

use super::{ApiPath, JmClient, COMMENT_PAGE_SIZE};
use crate::types::CommentPage;

/// 评论归属：官方 /forum 按 mode 区分——全站/漫画是 `mode=all`（漫画多带 aid），
/// 小说是 `mode=novel` + nid。注意带 `mode=all` 时官方会直接忽略 nid，只会回全站评论
///
/// 官方评论没有单独的章节参数，评论是按「章节（photo）」归档的，章节 id 就填在 aid 里；
/// 整本 id 恰好等于第 1 话的 id，所以「整本评论」实际只是第 1 话的评论
#[derive(Debug, Clone, Copy)]
enum CommentTarget {
    All,
    Comic(i64),
    Novel(i64),
    /// 某个用户发表过的评论（官方 /forum 的 uid 参数）
    User(i64),
}

impl CommentTarget {
    /// 拼官方接口的查询参数（page 是官方那套每页 10 条的页码）
    fn to_query(self, api_page: i64) -> serde_json::Value {
        let mut query = serde_json::Map::new();
        query.insert("page".to_string(), serde_json::Value::from(api_page));
        let mode = match self {
            CommentTarget::Novel(_) => "novel",
            CommentTarget::All | CommentTarget::Comic(_) | CommentTarget::User(_) => "all",
        };
        query.insert("mode".to_string(), serde_json::Value::from(mode));
        match self {
            CommentTarget::All => {}
            CommentTarget::Comic(aid) => {
                query.insert("aid".to_string(), serde_json::Value::from(aid));
            }
            CommentTarget::Novel(nid) => {
                query.insert("nid".to_string(), serde_json::Value::from(nid));
            }
            CommentTarget::User(uid) => {
                query.insert("uid".to_string(), serde_json::Value::from(uid));
            }
        }
        serde_json::Value::Object(query)
    }
}

/// 章节优先于整本漫画，两者都不传时读取全站最新评论。
fn comment_target(aid: Option<i64>, chapter_id: Option<i64>) -> CommentTarget {
    match (aid, chapter_id) {
        (_, Some(chapter_id)) => CommentTarget::Comic(chapter_id),
        (Some(aid), None) => CommentTarget::Comic(aid),
        (None, None) => CommentTarget::All,
    }
}

impl JmClient {
    /// 漫画评论：aid 传漫画 id 就是整本评论，不传就是全站最新评论
    ///
    /// chapter_id 传某一话的章节 id 时取这一话的评论：官方没有章节参数，
    /// 评论本身按章节（photo）归档，章节 id 直接当 aid 用（实测同一本第 2/3/4 话
    /// 的总数各不相同，且与整本的不同）。chapter_id 优先于 aid。
    ///
    #[instrument(level = "error", skip_all, fields(aid = ?aid, chapter_id = ?chapter_id, page = page))]
    pub async fn get_comments(
        &self,
        aid: Option<i64>,
        page: i64,
        chapter_id: Option<i64>,
    ) -> eyre::Result<CommentPage> {
        let target = comment_target(aid, chapter_id);
        self.get_comments_by_target(target, page).await
    }

    /// 我的评论：官方 /forum 的 uid 参数，响应结构与全站评论一致
    #[instrument(level = "error", skip_all, fields(uid = uid, page = page))]
    pub async fn get_user_comments(&self, uid: i64, page: i64) -> eyre::Result<CommentPage> {
        self.get_comments_by_target(CommentTarget::User(uid), page)
            .await
    }

    /// 小说评论：官方 /forum 要 mode=novel + nid=<小说id>，响应结构与漫画评论一致
    #[instrument(level = "error", skip_all, fields(nid = nid, page = page))]
    pub async fn get_novel_comments(&self, nid: i64, page: i64) -> eyre::Result<CommentPage> {
        self.get_comments_by_target(CommentTarget::Novel(nid), page)
            .await
    }

    /// 漫画 / 小说 / 全站评论共用的取页逻辑（说明见 get_comments）
    async fn get_comments_by_target(
        &self,
        target: CommentTarget,
        page: i64,
    ) -> eyre::Result<CommentPage> {
        const API_PAGE_SIZE: i64 = 10;
        const PAGES_PER_REQUEST: i64 = COMMENT_PAGE_SIZE / API_PAGE_SIZE;

        let first_api_page = (page.max(1) - 1) * PAGES_PER_REQUEST + 1;

        // 滚动列表一旦推进游标就不会再请求前一批，不能静默跳过其中失败的页。
        let feed = matches!(target, CommentTarget::All | CommentTarget::User(_));
        let fetch = |page| async move {
            let result = self.fetch_comment_api_page(target, page).await;
            if feed && result.is_err() {
                tokio::time::sleep(Duration::from_millis(350)).await;
                return self.fetch_comment_api_page(target, page).await;
            }
            result
        };
        let (first, second, third) = tokio::join!(
            fetch(first_api_page),
            fetch(first_api_page + 1),
            fetch(first_api_page + 2),
        );

        let head = first?;
        let total = head.total;
        let mut list = Vec::with_capacity(COMMENT_PAGE_SIZE as usize);
        let mut seen = std::collections::HashSet::new();
        for result in [Ok(head), second, third] {
            let part = match result {
                Ok(part) => part,
                Err(err) if feed => return Err(err),
                Err(_) => continue,
            };
            for comment in part.list {
                if seen.insert(comment.cid.clone()) {
                    list.push(comment);
                }
            }
        }
        list.truncate(COMMENT_PAGE_SIZE as usize);
        Ok(CommentPage { list, total })
    }

    /// 拉官方的一页评论（固定 10 条）
    #[instrument(level = "error", skip_all, fields(comment_target = ?target, api_page = api_page))]
    async fn fetch_comment_api_page(
        &self,
        target: CommentTarget,
        api_page: i64,
    ) -> eyre::Result<CommentPage> {
        let mut comment_page: CommentPage = self
            .request_decrypted(
                reqwest::Method::GET,
                ApiPath::GetComments,
                Some(target.to_query(api_page)),
                None,
                "获取评论失败",
                "将解密后的数据解析为CommentPage",
            )
            .await?;
        // 正文是 HTML，统一转成纯文本
        comment_page.strip_html();
        Ok(comment_page)
    }

    /// 发表漫画评论：POST /comment，表单 comment + aid
    /// - aid：整本评论传漫画 id；章节评论传该话的 photo id（和 /forum 的 aid 口径一致）
    /// - comment_id：回复某条评论时传父评论 CID，不传就是新评论
    #[instrument(level = "error", skip_all, fields(aid = aid, reply_to = ?comment_id))]
    pub async fn send_comment(
        &self,
        aid: i64,
        content: &str,
        comment_id: Option<&str>,
    ) -> eyre::Result<()> {
        let mut form = json!({
            "aid": aid,
            "comment": content,
        });
        if let Some(comment_id) = comment_id {
            form["comment_id"] = json!(comment_id);
        }

        // 评论是非幂等提交：只走当前线路一次，失败直接报错，不换线重发
        let data = self
            .request_decrypted_data_once(
                reqwest::Method::POST,
                ApiPath::SendComment,
                Some(form),
                "发表评论失败",
            )
            .await
            .map_err(|err| {
                tracing::warn!(reason = %err, "评论提交失败");
                eyre!("网络波动，评论没有发出去，请稍后再试")
            })?;

        // 官方返回 { status: "ok", msg: ... }；status 不是 ok 就把服务端原话带出来
        let resp: serde_json::Value = serde_json::from_str(&data)
            .wrap_err(format!("将解密后的数据解析为评论返回失败: {data}"))?;
        let status = resp
            .get("status")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        if status != "ok" {
            // 直接把服务端的原话抛给界面：限制规则会变，前端不该自己写死文案
            let message = resp
                .get("msg")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("");
            if message.is_empty() {
                return Err(eyre!("评论没有发出去，请稍后重试"));
            }
            return Err(eyre!("{message}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod comment_tests {
    use super::*;

    /// 官方没有章节参数：章节 id 必须落到 aid 上，且 chapter_id 优先于 aid
    #[test]
    fn chapter_comment_uses_chapter_id_as_aid() {
        assert!(matches!(
            comment_target(Some(1044827), Some(1044832)),
            CommentTarget::Comic(1044832)
        ));
        assert!(matches!(
            comment_target(Some(1044827), None),
            CommentTarget::Comic(1044827)
        ));
        assert!(matches!(comment_target(None, None), CommentTarget::All));

        let query = CommentTarget::Comic(1044832).to_query(2);
        assert_eq!(query["mode"], "all");
        assert_eq!(query["aid"], 1044832);
        assert_eq!(query["page"], 2);
    }
}
