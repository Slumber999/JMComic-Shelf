//! 统一处理 HTTP 状态、业务错误、响应解码和类型转换。

use std::time::{SystemTime, UNIX_EPOCH};

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, KeyInit};
use aes::Aes256;
use base64::engine::general_purpose;
use base64::Engine;
use eyre::{eyre, OptionExt, WrapErr};

use super::{ApiPath, JmClient};
use crate::responses::JmResp;
use crate::utils;

const APP_DATA_SECRET: &str = "185Hcomic3PAPP7R";

impl JmClient {
    /// 各接口通用的响应处理：状态码 → JmResp → code → data → 解密，返回解密后的 JSON 文本
    /// - `err_title`：状态码 / code / data 失败时的文案前缀，各接口自己的说法
    /// - `unauthorized_err`：401 的专属文案；None 时 401 按普通状态码处理
    pub(super) async fn request_decrypted_data(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        query: Option<serde_json::Value>,
        form: Option<serde_json::Value>,
        err_title: &str,
        unauthorized_err: Option<&str>,
    ) -> eyre::Result<String> {
        self.request_decrypted_data_with(
            method,
            path,
            query,
            form,
            err_title,
            unauthorized_err,
            None,
        )
        .await
    }

    /// 同上，外加 `no_data_err`：data 不是加密字符串时的专属文案。
    /// 签到接口没登录/没数据时返回的是 `data: []`（HTTP 200），单独给个人话
    pub(super) async fn request_decrypted_data_with(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        query: Option<serde_json::Value>,
        form: Option<serde_json::Value>,
        err_title: &str,
        unauthorized_err: Option<&str>,
        no_data_err: Option<&str>,
    ) -> eyre::Result<String> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let (status, body) = self.jm_request(method, path, query, form, ts, true).await?;
        decode_response(status, &body, ts, err_title, unauthorized_err, no_data_err)
    }

    /// 只走当前线路一次，响应处理与 request_decrypted_data_with 相同
    pub(super) async fn request_decrypted_data_once(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        form: Option<serde_json::Value>,
        err_title: &str,
    ) -> eyre::Result<String> {
        let ts = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let (status, body) = self.jm_request_once(method, path, form, ts).await?;
        decode_response(status, &body, ts, err_title, None, None)
    }

    /// 在 request_decrypted_data 之后把解密后的 JSON 文本反序列化为 T
    /// - `parse_err_title`：反序列化失败的文案前缀，最终文案是 `{parse_err_title}失败: {data}`
    pub(super) async fn request_decrypted<T: serde::de::DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: ApiPath,
        query: Option<serde_json::Value>,
        form: Option<serde_json::Value>,
        err_title: &str,
        parse_err_title: &str,
    ) -> eyre::Result<T> {
        let data = self
            .request_decrypted_data(method, path, query, form, err_title, None)
            .await?;
        // 尝试将解密后的数据解析为T
        serde_json::from_str::<T>(&data).wrap_err(format!("{parse_err_title}失败: {data}"))
    }
}

/// 单次提交和可换线请求使用相同的响应校验，只有发送策略不同。
fn decode_response(
    status: reqwest::StatusCode,
    body: &str,
    ts: u64,
    err_title: &str,
    unauthorized_err: Option<&str>,
    no_data_err: Option<&str>,
) -> eyre::Result<String> {
    let jm_resp = checked_response(status, body, err_title, unauthorized_err)?;
    // 检查JmResp的data字段
    let Some(data) = jm_resp.data.as_str() else {
        if let Some(message) = no_data_err {
            return Err(eyre!("{message}"));
        }
        return Err(eyre!("{err_title}，data字段不是字符串: {jm_resp:?}"));
    };
    // 解密data字段
    decrypt_data(ts, data)
}

/// 先校验 HTTP 与业务状态。部分写入接口的 data 是明文回执。
pub(super) fn checked_response(
    status: reqwest::StatusCode,
    body: &str,
    err_title: &str,
    unauthorized_err: Option<&str>,
) -> eyre::Result<JmResp> {
    if let Some(message) = unauthorized_err {
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(eyre!("{message}"));
        }
    }
    if status != reqwest::StatusCode::OK {
        // 服务端原文（可能是它自己的错误页 / SQL 报错）只进日志，不给用户看
        tracing::error!(err_title, status = %status, body = %body, "接口返回了预料之外的状态码");
        return Err(eyre!("{err_title}，预料之外的状态码({status})，请稍后重试"));
    }
    // 原文只进日志，用户只看一句人话
    let jm_resp = match serde_json::from_str::<JmResp>(body) {
        Ok(jm_resp) => jm_resp,
        Err(err) => {
            tracing::error!(err_title, body = %body, reason = %err, "将body解析为JmResp失败");
            return Err(eyre!(
                "{err_title}，服务端返回的不是接口数据（可能是临时故障），请稍后重试"
            ));
        }
    };
    // 检查JmResp的code字段
    if jm_resp.code != 200 {
        return Err(eyre!("{err_title}，预料之外的code: {jm_resp:?}"));
    }
    Ok(jm_resp)
}

/// 解密接口返回的 data 字段（AES-256-ECB + PKCS#7）
/// 对空数据、无效编码或截断的响应返回错误。
pub(super) fn decrypt_data(ts: u64, data: &str) -> eyre::Result<String> {
    // 使用Base64解码传入的数据，得到AES-256-ECB加密的数据
    let aes256_ecb_encrypted_data = general_purpose::STANDARD
        .decode(data)
        .wrap_err("接口返回的 data 不是合法的 base64")?;

    if aes256_ecb_encrypted_data.is_empty() || aes256_ecb_encrypted_data.len() % 16 != 0 {
        return Err(eyre!(
            "接口返回的 data 长度不合法({}字节)，不是 AES-256-ECB 数据",
            aes256_ecb_encrypted_data.len()
        ));
    }

    // 生成密钥
    let key = utils::md5_hex(&format!("{ts}{APP_DATA_SECRET}"));
    // 使用AES-256-ECB进行解密
    let cipher = Aes256::new(GenericArray::from_slice(key.as_bytes()));
    let decrypted_data_with_padding: Vec<u8> = aes256_ecb_encrypted_data
        .chunks(16)
        .map(GenericArray::clone_from_slice)
        .flat_map(|mut block| {
            cipher.decrypt_block(&mut block);
            block.to_vec()
        })
        .collect();

    let padding_length = *decrypted_data_with_padding
        .last()
        .ok_or_eyre("解密结果为空")? as usize;
    if padding_length == 0
        || padding_length > 16
        || padding_length > decrypted_data_with_padding.len()
    {
        return Err(eyre!("解密后 PKCS#7 填充长度不合法({padding_length})"));
    }

    let unpadded_len = decrypted_data_with_padding.len() - padding_length;
    let decrypted_data = String::from_utf8(decrypted_data_with_padding[..unpadded_len].to_vec())
        .wrap_err("解密后的数据不是 UTF-8")?;
    Ok(decrypted_data)
}

#[cfg(test)]
mod decrypt_tests {
    use super::*;
    use aes::cipher::BlockEncrypt;
    use base64::engine::general_purpose;
    use base64::Engine;

    /// 用同一个密钥按 AES-256-ECB 加密（调用方自己保证 16 字节对齐）
    fn encrypt(ts: u64, plain: &[u8]) -> String {
        assert_eq!(plain.len() % 16, 0);
        let key = utils::md5_hex(&format!("{ts}{APP_DATA_SECRET}"));
        let cipher = Aes256::new(GenericArray::from_slice(key.as_bytes()));
        let encrypted: Vec<u8> = plain
            .chunks(16)
            .flat_map(|chunk| {
                let mut block = GenericArray::clone_from_slice(chunk);
                cipher.encrypt_block(&mut block);
                block.to_vec()
            })
            .collect();
        general_purpose::STANDARD.encode(encrypted)
    }

    #[test]
    fn decrypt_data_should_round_trip() {
        let ts = 1_700_000_000_u64;
        let plain = "{\"hello\":\"世界\"}".as_bytes();
        let padding = 16 - plain.len() % 16;
        let mut padded = plain.to_vec();
        padded.extend(std::iter::repeat(padding as u8).take(padding));

        let data = encrypt(ts, &padded);
        assert_eq!(decrypt_data(ts, &data).unwrap(), "{\"hello\":\"世界\"}");
    }

    #[test]
    fn decrypt_data_should_return_error_instead_of_panicking() {
        let ts = 1_700_000_000_u64;

        assert!(decrypt_data(ts, "").is_err());
        // 不是 base64
        assert!(decrypt_data(ts, "not base64!!").is_err());
        // 长度不是 16 的倍数
        let short = general_purpose::STANDARD.encode([1_u8, 2, 3]);
        assert!(decrypt_data(ts, &short).is_err());
        // 长度合法但 PKCS#7 填充长度为 0（以前会算出 len-0 而不报错，属于数据不对）
        let zero_padding = encrypt(ts, &[0_u8; 16]);
        assert!(decrypt_data(ts, &zero_padding).is_err());
        // 填充长度 > 16（以前 `len - padding` 会下溢 panic）
        let mut bad = vec![0_u8; 15];
        bad.push(200);
        let bad_padding = encrypt(ts, &bad);
        assert!(decrypt_data(ts, &bad_padding).is_err());
    }

    #[test]
    fn response_preserves_endpoint_errors() {
        use reqwest::StatusCode;
        let decode = |status, body| {
            decode_response(status, body, 0, "读取", Some("请登录"), Some("缺少数据"))
        };
        assert_eq!(
            decode(StatusCode::UNAUTHORIZED, "")
                .unwrap_err()
                .to_string(),
            "请登录"
        );
        let empty = r#"{"code":200,"data":[]}"#;
        assert_eq!(
            decode(StatusCode::OK, empty).unwrap_err().to_string(),
            "缺少数据"
        );
        let generic = decode_response(StatusCode::OK, empty, 0, "提交", None, None).unwrap_err();
        assert!(generic.to_string().contains("data字段不是字符串"));
        assert!(decode(StatusCode::OK, r#"{"code":400,"data":[]}"#)
            .unwrap_err()
            .to_string()
            .contains("预料之外的code"));
    }

    #[test]
    fn response_does_not_display_html_error_pages() {
        use reqwest::StatusCode;
        for status in [StatusCode::BAD_GATEWAY, StatusCode::OK] {
            let err = decode_response(status, "<html>internal error</html>", 0, "读取", None, None)
                .unwrap_err();
            assert!(err.to_string().starts_with("读取"));
            assert!(!err.to_string().contains("internal error"));
        }
    }
}
