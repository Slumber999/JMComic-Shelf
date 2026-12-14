use serde::{Deserialize, Serialize};
use specta::Type;

use super::{lenient_bool, lenient_f64, lenient_string, string_to_i64};

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", default)]
pub struct GetUserProfileRespData {
    #[serde(deserialize_with = "lenient_string")]
    pub uid: String,
    #[serde(deserialize_with = "lenient_string")]
    pub username: String,
    #[serde(deserialize_with = "lenient_string")]
    pub email: String,
    #[serde(deserialize_with = "lenient_string")]
    pub emailverified: String,
    #[serde(deserialize_with = "lenient_string")]
    pub photo: String,
    #[serde(deserialize_with = "lenient_string")]
    pub fname: String,
    #[serde(deserialize_with = "lenient_string")]
    pub gender: String,
    pub message: Option<String>,
    #[serde(deserialize_with = "string_to_i64")]
    pub coin: i64,
    #[serde(rename = "album_favorites", deserialize_with = "string_to_i64")]
    pub album_favorites: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub s: String,
    #[serde(rename = "level_name", deserialize_with = "lenient_string")]
    pub level_name: String,
    #[serde(deserialize_with = "string_to_i64")]
    pub level: i64,
    #[serde(deserialize_with = "string_to_i64")]
    pub next_level_exp: i64,
    #[serde(deserialize_with = "lenient_string")]
    pub exp: String,
    #[serde(deserialize_with = "lenient_f64")]
    pub exp_percent: f64,
    #[serde(rename = "album_favorites_max", deserialize_with = "string_to_i64")]
    pub album_favorites_max: i64,
    #[serde(rename = "ad_free", deserialize_with = "lenient_bool")]
    pub ad_free: bool,
    #[serde(deserialize_with = "lenient_string")]
    pub charge: String,
    #[serde(deserialize_with = "lenient_string")]
    pub jar: String,
    #[serde(rename = "invitation_qrcode", deserialize_with = "lenient_string")]
    pub invitation_qrcode: String,
    #[serde(rename = "invitation_url", deserialize_with = "lenient_string")]
    pub invitation_url: String,
    #[serde(rename = "invited_cnt", deserialize_with = "lenient_string")]
    pub invited_cnt: String,
}
