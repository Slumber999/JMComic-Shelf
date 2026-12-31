//! 收藏夹、漫画收藏和收藏标签。分页合并见 favorite_pages。

use eyre::{eyre, WrapErr};
use serde_json::json;
use tracing::instrument;

use super::{ApiPath, JmClient};
use crate::responses::{FavoriteFolderActionRespData, GetFavoriteRespData, ToggleFavoriteRespData};
use crate::types::FavoriteSort;

impl JmClient {
    #[instrument(
        level = "error",
        skip_all,
        fields(folder_id = folder_id, page = page, sort = ?sort)
    )]
    pub async fn get_favorite_folder(
        &self,
        folder_id: i64,
        page: i64,
        sort: FavoriteSort,
    ) -> eyre::Result<GetFavoriteRespData> {
        let query = json!({
            "page": page,
            "o": sort.as_str(),
            "folder_id": folder_id,
        });
        // 发送获取收藏夹请求
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetFavoriteFolder,
            Some(query),
            None,
            "获取收藏夹失败",
            "将解密后的data字段解析为GetFavoriteRespData",
        )
        .await
    }

    #[instrument(level = "error", skip_all, fields(aid = aid))]
    pub async fn toggle_favorite_comic(&self, aid: i64) -> eyre::Result<ToggleFavoriteRespData> {
        let form = json!({
            "aid": aid,
        });
        // 发送 收藏/取消收藏 请求
        self.request_decrypted(
            reqwest::Method::POST,
            ApiPath::GetFavoriteFolder,
            None,
            Some(form),
            "收藏/取消收藏 失败",
            "将解密后的data字段解析为ToggleFavoriteRespData",
        )
        .await
    }

    /// 用户收藏的搜索标签（官方 `/tags_favorite`，最多 50 个）
    #[instrument(level = "error", skip_all)]
    pub async fn get_favorite_tags(&self) -> eyre::Result<Vec<String>> {
        let data = self
            .request_decrypted_data(
                reqwest::Method::GET,
                ApiPath::FavoriteTags,
                None,
                None,
                "获取收藏标签失败",
                None,
            )
            .await?;
        let value: serde_json::Value = serde_json::from_str(&data).wrap_err("解析收藏标签失败")?;
        let list = value
            .get("list")
            .or_else(|| value.get("data"))
            .unwrap_or(&value);
        let items = list
            .as_array()
            .ok_or_else(|| eyre!("收藏标签列表格式异常"))?;
        Ok(items
            .iter()
            .filter_map(|item| {
                item.as_str().map(str::to_string).or_else(|| {
                    item.get("tag")
                        .and_then(|tag| tag.as_str())
                        .map(str::to_string)
                })
            })
            .collect())
    }

    #[instrument(level = "error", skip_all)]
    pub async fn update_favorite_tags(&self, tags: &[String], add: bool) -> eyre::Result<()> {
        if tags.is_empty()
            || tags
                .iter()
                .any(|tag| tag.trim().is_empty() || tag.contains(','))
        {
            return Err(eyre!("收藏标签为空或含有分隔符"));
        }
        let form = json!({
            "type": if add { "add" } else { "remove" },
            "tags": tags.join(","),
        });
        let data = self
            .request_decrypted_data(
                reqwest::Method::POST,
                ApiPath::UpdateFavoriteTags,
                None,
                Some(form),
                "更新收藏标签失败",
                None,
            )
            .await?;
        let response: FavoriteFolderActionRespData =
            serde_json::from_str(&data).wrap_err("解析收藏标签更新结果失败")?;
        if response.status != "ok" {
            return Err(eyre!("更新收藏标签失败: {}", response.msg));
        }
        Ok(())
    }

    #[instrument(level = "error", skip_all, fields(aid = aid, folder_id = folder_id))]
    pub async fn move_favorite_to_folder(&self, aid: i64, folder_id: &str) -> eyre::Result<()> {
        let form = json!({
            "type": "move",
            "folder_id": folder_id,
            "aid": aid,
        });
        let data = self
            .request_decrypted_data(
                reqwest::Method::POST,
                ApiPath::ManageFavoriteFolder,
                None,
                Some(form),
                "移动收藏夹失败",
                None,
            )
            .await?;
        // 这个接口即使操作没生效也可能返回 code 200，要自己看 status：
        // 解析不出来（限流页、错误页）就是没成功，不能按默认值当成功放过去
        let action_resp_data: FavoriteFolderActionRespData =
            serde_json::from_str(&data).wrap_err("移动收藏夹失败：响应解析失败")?;
        if !action_resp_data.status.is_empty() && action_resp_data.status != "ok" {
            return Err(eyre!(
                "移动收藏夹失败: {}",
                if action_resp_data.msg.is_empty() {
                    action_resp_data.status.clone()
                } else {
                    action_resp_data.msg.clone()
                }
            ));
        }
        Ok(())
    }
}
