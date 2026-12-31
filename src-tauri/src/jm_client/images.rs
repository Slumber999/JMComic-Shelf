//! 图片线路探测、切换、下载和格式识别。

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use eyre::{eyre, WrapErr};
use image::ImageFormat;
use reqwest::StatusCode;
use serde_json::json;
use tracing::instrument;

use super::{JmClient, USER_AGENT};
use crate::lines;

impl JmClient {
    /// 下载图片：地址属于已知图片线路时，失败会自动换下一条线路重试（issue #195）
    #[instrument(level = "error", skip_all, fields(url = url))]
    pub async fn get_img_data_and_format(&self, url: &str) -> eyre::Result<(Bytes, ImageFormat)> {
        let Some(host) = url_host(url) else {
            return self.fetch_img_data_and_format_once(url).await;
        };
        // 不是图片线路的地址（自定义域名等）不做 fallback
        if !lines::is_image_line(host) {
            return self.fetch_img_data_and_format_once(url).await;
        }

        let candidates = lines::image_line_candidates(host);
        for domain in &candidates {
            let target = if *domain == host {
                url.to_string()
            } else {
                replace_url_host(url, domain)
            };
            match self.fetch_img_data_and_format_once(&target).await {
                Ok(result) => {
                    lines::mark_image_line_ok(domain);
                    return Ok(result);
                }
                Err(err) => {
                    // 每条线路的失败原因单独留一条 warn，聚合错误只给人话
                    tracing::warn!(
                        domain = *domain,
                        message = %err,
                        "图片线路失败，自动换下一条"
                    );
                    lines::mark_image_line_failed(domain);
                }
            }
        }

        Err(eyre!(
            "图片线路全部失败（已尝试{}条）：请到设置里换一条图片线路，或检查代理是否正常",
            candidates.len()
        ))
    }

    #[instrument(level = "error", skip_all, fields(url = url))]
    async fn fetch_img_data_and_format_once(
        &self,
        url: &str,
    ) -> eyre::Result<(Bytes, ImageFormat)> {
        let request = self
            .img_client
            .read()
            .get(url)
            .header("user-agent", USER_AGENT);
        let mut image_data = read_image_body(request.send().await?).await?;

        if image_data.is_empty() {
            let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
            let query = json!({"ts": ts});
            let request = self.img_client.read().get(url).query(&query);

            image_data = read_image_body(request.send().await?).await?;
        }

        let format = image::guess_format(&image_data)
            .wrap_err("无法从图片数据中猜测出图片格式，可能图片数据不完整或已损坏")?;

        Ok((image_data, format))
    }
}

/// 图片响应转字节：非 200 连正文一起报错（正文通常是 CDN 的错误页）
async fn read_image_body(http_resp: reqwest::Response) -> eyre::Result<Bytes> {
    let status = http_resp.status();
    if status != StatusCode::OK {
        let text = http_resp.text().await?;
        return Err(eyre!("下载图片失败，预料之外的状态码({status}): {text}"));
    }
    Ok(http_resp.bytes().await?)
}

/// 取出 url 的 host
fn url_host(url: &str) -> Option<&str> {
    url.split_once("://")?.1.split(['/', '?', '#']).next()
}

/// 换掉 url 的 host，路径和查询串保持不变
fn replace_url_host(url: &str, domain: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('/') {
            Some((_host, path)) => format!("{scheme}://{domain}/{path}"),
            None => format!("{scheme}://{domain}"),
        },
        None => format!("https://{domain}"),
    }
}

/// 轻量探测某条图片线路：图片 CDN 对根路径一般返回 403，只要能连上就算可用
pub async fn probe_image_domain(client: &reqwest::Client, domain: &str) -> eyre::Result<Duration> {
    let start = Instant::now();
    let http_resp = client
        .get(format!("https://{domain}/"))
        .header("user-agent", USER_AGENT)
        .send()
        .await?;
    let status = http_resp.status();
    let elapsed = start.elapsed();

    if status.is_server_error() {
        return Err(eyre!("状态码 {status}"));
    }

    Ok(elapsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_host_should_parse_host() {
        assert_eq!(
            url_host("https://cdn-msp2.jmapiproxy2.cc/media/photos/1/2.webp"),
            Some("cdn-msp2.jmapiproxy2.cc")
        );
        assert_eq!(
            url_host("https://cdn-msp2.jmapiproxy2.cc"),
            Some("cdn-msp2.jmapiproxy2.cc")
        );
        assert_eq!(
            url_host("https://cdn-msp2.jmapiproxy2.cc?x=1"),
            Some("cdn-msp2.jmapiproxy2.cc")
        );
        assert_eq!(url_host("/media/photos/1/2.webp"), None);
    }

    #[test]
    fn replace_url_host_should_keep_path_and_query() {
        let url = "https://cdn-msp2.jmapiproxy2.cc/media/photos/432873/00001.webp?ts=1";
        assert_eq!(
            replace_url_host(url, "cdn-msp3.jmapiproxy1.cc"),
            "https://cdn-msp3.jmapiproxy1.cc/media/photos/432873/00001.webp?ts=1"
        );
        assert_eq!(
            replace_url_host(
                "https://cdn-msp3.18comic.vip/media/albums/1.jpg",
                "cdn-msp2.jmapiproxy2.cc"
            ),
            "https://cdn-msp2.jmapiproxy2.cc/media/albums/1.jpg"
        );
    }
}
