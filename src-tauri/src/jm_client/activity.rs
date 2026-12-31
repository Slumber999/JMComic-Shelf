//! 浏览记录与站内通知。

use std::time::{SystemTime, UNIX_EPOCH};

use eyre::{eyre, WrapErr};
use serde_json::json;
use tracing::instrument;

use super::response::{checked_response, decrypt_data};
use super::{ApiPath, JmClient};
use crate::types::{NotificationItem, NotificationPage, WatchHistoryDeleteResp, WatchHistoryPage};

impl JmClient {
    /// 浏览记录：page 从 1 开始，返回的是漫画元数据（与漫画列表元素同形）
    #[instrument(level = "error", skip_all, fields(page = page))]
    pub async fn get_watch_history(&self, page: i64) -> eyre::Result<WatchHistoryPage> {
        let query = json!({
            "page": page,
        });
        self.request_decrypted(
            reqwest::Method::GET,
            ApiPath::WatchList,
            Some(query),
            None,
            "获取浏览记录失败",
            "将解密后的数据解析为WatchHistoryPage",
        )
        .await
    }

    /// 删除一条浏览记录：表单 `id=<记录id>`，服务端只回 {"status":1,"msg":"刪除成功"}
    #[instrument(level = "error", skip_all, fields(id = id))]
    pub async fn delete_watch_history(&self, id: &str) -> eyre::Result<()> {
        let form = json!({
            "id": id,
        });
        let data = self
            .request_decrypted_data(
                reqwest::Method::POST,
                ApiPath::WatchList,
                None,
                Some(form),
                "删除浏览记录失败",
                None,
            )
            .await?;

        // status 不是 1 就是没删掉，服务端的说法在 msg 里
        let resp: WatchHistoryDeleteResp = serde_json::from_str(&data).wrap_err(format!(
            "将解密后的数据解析为WatchHistoryDeleteResp失败: {data}"
        ))?;
        if resp.status != 1 {
            return Err(eyre!(
                "删除浏览记录失败，服务端返回 status={}: {}",
                resp.status,
                resp.msg
            ));
        }
        Ok(())
    }

    /// 官方通知列表：GET /notifications（需要登录态）
    /// - 官方可能返回裸数组，也可能返回 {total, list}，两种都接
    #[instrument(level = "error", skip_all)]
    pub async fn get_notifications(&self) -> eyre::Result<NotificationPage> {
        let data = self
            .request_decrypted_data_with(
                reqwest::Method::GET,
                ApiPath::Notifications,
                None,
                None,
                "获取通知失败",
                Some("获取通知失败，请先登录"),
                // 未登录时官方回 {"code":200,"data":[],"errorMsg":"請登入!"}
                Some("获取通知失败，请先登录"),
            )
            .await?;
        if let Ok(page) = serde_json::from_str::<NotificationPage>(&data) {
            return Ok(page);
        }
        let list = serde_json::from_str::<Vec<NotificationItem>>(&data)
            .wrap_err(format!("将解密后的数据解析为通知列表失败: {data}"))?;
        let total = i64::try_from(list.len()).unwrap_or(i64::MAX);
        Ok(NotificationPage { total, list })
    }

    /// 标记一条通知为已读：POST /notifications，表单 `id` + `read=1`
    #[instrument(level = "error", skip_all, fields(id = id))]
    pub async fn mark_notification_read(&self, id: i64) -> eyre::Result<()> {
        let form = json!({
            "id": id,
            "read": 1,
        });
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let (status, body) = self
            .jm_request(
                reqwest::Method::POST,
                ApiPath::Notifications,
                None,
                Some(form),
                ts,
                true,
            )
            .await?;
        if read_acknowledged(status, &body, ts)? {
            return Ok(());
        }
        // 回执格式变化时只回查一次列表，不重复提交，也不把其他通知的已读状态当成功。
        let page = self.get_notifications().await?;
        if page.list.iter().any(|item| item.id == id && item.read) {
            return Ok(());
        }
        Err(eyre!("未能确认通知已读"))
    }
}

fn read_acknowledged(status: reqwest::StatusCode, body: &str, ts: u64) -> eyre::Result<bool> {
    let resp = checked_response(
        status,
        body,
        "标记通知已读失败",
        Some("标记通知已读失败，请先登录"),
    )?;
    if !resp.error_msg.trim().is_empty() {
        return Err(eyre!("标记通知已读失败: {}", resp.error_msg));
    }
    let Some(data) = resp.data.as_str() else {
        return Ok(false);
    };
    // 已读回执可能是明文，旧版接口也可能返回加密的确认文案。
    let confirmed = |text: &str| matches!(text.trim().trim_matches('"'), "通知已讀" | "通知已读");
    Ok(confirmed(data)
        || (data.is_ascii() && decrypt_data(ts, data).is_ok_and(|text| confirmed(&text))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;

    #[test]
    fn notification_read_accepts_plain_acknowledgements() {
        for data in ["通知已讀", "通知已读"] {
            let body = json!({"code": 200, "data": data}).to_string();
            assert!(read_acknowledged(StatusCode::OK, &body, 0).unwrap());
        }
    }

    #[test]
    fn notification_read_rejects_errors_and_rechecks_unknown_replies() {
        for body in [
            r#"{"code":403,"data":"通知已讀"}"#,
            r#"{"code":200,"data":[],"errorMsg":"請登入!"}"#,
            "<html>error</html>",
        ] {
            assert!(read_acknowledged(StatusCode::OK, body, 0).is_err());
        }
        assert!(read_acknowledged(StatusCode::UNAUTHORIZED, "", 0).is_err());
        for data in [json!("未知回执"), json!(""), json!([])] {
            let body = json!({"code": 200, "data": data}).to_string();
            assert!(!read_acknowledged(StatusCode::OK, &body, 0).unwrap());
        }
    }
}
