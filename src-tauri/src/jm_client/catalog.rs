//! 漫画搜索、排行榜、每周连载与分类树。

use eyre::eyre;
use serde_json::json;
use tracing::instrument;

use super::{ApiPath, JmClient};
use crate::responses::{
    GetWeeklyInfoRespData, GetWeeklyRespData, RedirectRespData, SearchResp, SearchRespData,
};
use crate::types::{CategoryNode, CategoryResp, SearchSort, SubCategoryNode, TagBlock};

impl JmClient {
    #[instrument(
        level = "error",
        skip_all,
        fields(keyword = keyword, page = page, sort = ?sort)
    )]
    pub async fn search(
        &self,
        keyword: &str,
        page: i64,
        sort: SearchSort,
        year: Option<i64>,
        month: Option<i64>,
    ) -> eyre::Result<SearchResp> {
        // y/m 是官方的年月筛选（0 表示不限）
        let query = json!({
            "main_tag": 0,
            "search_query": keyword,
            "page": page,
            "o": sort.as_str(),
            "y": year.unwrap_or(0),
            "m": month.unwrap_or(0),
        });
        // 发送搜索请求
        let data = self
            .request_decrypted_data(
                reqwest::Method::GET,
                ApiPath::Search,
                Some(query),
                None,
                "搜索失败",
                None,
            )
            .await?;
        // 尝试将解密后的数据解析为 RedirectRespData
        if let Ok(redirect_resp_data) = serde_json::from_str::<RedirectRespData>(&data) {
            let comic_resp_data = self.get_comic(redirect_resp_data.redirect_aid).await?;
            return Ok(SearchResp::ComicRespData(Box::new(comic_resp_data)));
        }
        // 尝试将解密后的data字段解析为 SearchRespData
        if let Ok(search_resp_data) = serde_json::from_str::<SearchRespData>(&data) {
            return Ok(SearchResp::SearchRespData(search_resp_data));
        }
        Err(eyre!(
            "将解密后的数据解析为SearchRespData或RedirectRespData失败: {data}"
        ))
    }

    #[instrument(
        level = "error",
        skip_all,
        fields(category = category, order = order, page = page)
    )]
    pub async fn get_ranking(
        &self,
        category: &str,
        order: &str,
        page: i64,
    ) -> eyre::Result<SearchRespData> {
        let query = json!({
            "c": category,
            "o": order,
            "page": page,
        });
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetRanking,
            Some(query),
            None,
            "获取排行榜失败",
            "将解密后的数据解析为SearchRespData",
        )
        .await
    }

    #[instrument(level = "error", skip_all)]
    pub async fn get_weekly_info(&self) -> eyre::Result<GetWeeklyInfoRespData> {
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetWeeklyInfo,
            None,
            None,
            "获取每周必看信息失败",
            "将解密后的data字段解析为GetWeeklyInfoRespData",
        )
        .await
    }

    #[instrument(
        level = "error",
        skip_all,
        fields(category_id = category_id, type_id = type_id)
    )]
    pub async fn get_weekly(
        &self,
        category_id: &str,
        type_id: &str,
    ) -> eyre::Result<GetWeeklyRespData> {
        let query = json!({
            "id": category_id,
            "type": type_id,
        });
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetWeekly,
            Some(query),
            None,
            "获取每周必看信息失败",
            "将解密后的data字段解析为GetWeeklyRespData",
        )
        .await
    }

    /// 每周连载更新：type = all / manga / hanman，date = 1..7（周一..周日），page 从 1 开始
    #[instrument(level = "error", skip_all, fields(type_id = type_id, date = date, page = page))]
    pub async fn get_serialization(
        &self,
        type_id: &str,
        date: i64,
        page: i64,
    ) -> eyre::Result<GetWeeklyRespData> {
        let query = json!({
            "type": type_id,
            "date": date,
            "page": page,
        });
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::GetSerialization,
            Some(query),
            None,
            "获取连载更新失败",
            "将解密后的data字段解析为GetWeeklyRespData",
        )
        .await
    }

    /// 官方分类树 + 常用标签分组
    /// - categories: 主分类（含作品数）与其子分类
    /// - blocks: 官方常用标签，按主题分组（主题A漫 / 角色扮演 / 特殊PLAY / 其他）
    #[instrument(level = "error", skip_all)]
    pub async fn get_categories(&self) -> eyre::Result<CategoryResp> {
        let value: serde_json::Value = self
            .request_decrypted(
                reqwest::Method::GET,
                ApiPath::GetCategories,
                None,
                None,
                "获取分类失败",
                "将解密后的分类数据解析为JSON",
            )
            .await?;

        Ok(parse_categories(&value))
    }
}

fn json_to_i64(value: &serde_json::Value) -> i64 {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or(0)
}

fn json_to_string(value: &serde_json::Value) -> String {
    value.as_str().map_or_else(String::new, str::to_string)
}

fn parse_categories(value: &serde_json::Value) -> CategoryResp {
    let categories = value
        .get("categories")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| CategoryNode {
                    id: json_to_i64(&item["id"]),
                    name: json_to_string(&item["name"]),
                    slug: json_to_string(&item["slug"]),
                    total_albums: json_to_i64(&item["total_albums"]),
                    sub_categories: item
                        .get("sub_categories")
                        .and_then(serde_json::Value::as_array)
                        .map(|subs| {
                            subs.iter()
                                .map(|sub| SubCategoryNode {
                                    cid: json_to_i64(&sub["CID"]),
                                    name: json_to_string(&sub["name"]),
                                    slug: json_to_string(&sub["slug"]),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();

    let blocks = value
        .get("blocks")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| TagBlock {
                    title: json_to_string(&item["title"]),
                    content: item
                        .get("content")
                        .and_then(serde_json::Value::as_array)
                        .map(|tags| {
                            tags.iter()
                                .filter_map(serde_json::Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();

    CategoryResp { categories, blocks }
}
