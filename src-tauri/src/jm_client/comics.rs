//! 漫画详情、章节和图片分块参数。

use std::time::{SystemTime, UNIX_EPOCH};

use eyre::eyre;
use serde_json::json;
use tracing::instrument;

use super::{ApiPath, JmClient};
use crate::responses::{GetChapterRespData, GetComicRespData};

impl JmClient {
    #[instrument(level = "error", skip_all, fields(aid = aid))]
    pub async fn get_comic(&self, aid: i64) -> eyre::Result<GetComicRespData> {
        let query = json!({"id": aid,});
        // 发送获取漫画请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetComic,
            Some(query),
            None,
            "获取漫画失败",
            "将解密后的data字段解析为GetComicRespData",
        )
        .await
    }

    #[instrument(level = "error", skip_all, fields(chapter_id = id))]
    pub async fn get_chapter(&self, id: i64) -> eyre::Result<GetChapterRespData> {
        let query = json!({"id": id,});
        // 发送获取章节请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetChapter,
            Some(query),
            None,
            "获取章节失败",
            "将解密后的data字段解析为GetChapterRespData",
        )
        .await
    }

    #[instrument(level = "error", skip_all, fields(chapter_id = id))]
    pub async fn get_scramble_id(&self, id: i64) -> eyre::Result<i64> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let query = json!({
            "id": id,
            "v": ts,
            "mode": "vertical",
            "page": 0,
            "app_img_shunt": 1,
            "express": "off",
        });
        // 发送获取scramble_id请求
        let (status, body) = self.jm_get(ApiPath::GetScrambleId, Some(query), ts).await?;
        // 检查http响应状态码
        if status != reqwest::StatusCode::OK {
            return Err(eyre!(
                "获取scramble_id失败，预料之外的状态码({status}): {body}"
            ));
        }
        // 从body中提取scramble_id，如果提取失败则使用默认值
        let scramble_id = body
            .split("var scramble_id = ")
            .nth(1)
            .and_then(|s| s.split(';').next())
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(220_980);
        Ok(scramble_id)
    }
}
