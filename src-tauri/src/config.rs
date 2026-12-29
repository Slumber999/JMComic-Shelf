use std::path::{Path, PathBuf};

use crate::types::{DownloadFormat, ProxyMode};
use crate::utils::write_file_atomic;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};

/// 官方 API 线路：顺序与设置页的「线路1..线路6」一致
pub fn api_line_domains() -> [(ApiDomainMode, &'static str); 6] {
    [
        (ApiDomainMode::Domain1, API_DOMAIN_1),
        (ApiDomainMode::Domain2, API_DOMAIN_2),
        (ApiDomainMode::Domain3, API_DOMAIN_3),
        (ApiDomainMode::Domain4, API_DOMAIN_4),
        (ApiDomainMode::Domain5, API_DOMAIN_5),
        (ApiDomainMode::Domain6, API_DOMAIN_6),
    ]
}

/// 2025 年官方在用的 6 条 API 线路，顺序即设置页的线路 1..6
const API_DOMAIN_1: &str = "www.cdnbea.net";
const API_DOMAIN_2: &str = "www.cdnhth.net";
const API_DOMAIN_3: &str = "www.cdnhjk.net";
const API_DOMAIN_4: &str = "www.cdnutc.cc";
const API_DOMAIN_5: &str = "www.cdngwc.net";
const API_DOMAIN_6: &str = "www.cdngwc.club";

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub username: String,
    pub password: String,
    /// 启动时是否自动用记住的账号登录
    pub auto_login: bool,
    pub download_dir: PathBuf,
    pub export_dir: PathBuf,
    pub download_format: DownloadFormat,
    pub dir_fmt: String,
    pub proxy_mode: ProxyMode,
    pub proxy_host: String,
    pub proxy_port: u16,
    pub enable_file_logger: bool,
    pub chapter_concurrency: usize,
    pub chapter_download_interval_sec: u64,
    pub img_concurrency: usize,
    pub img_download_interval_sec: u64,
    pub download_all_favorites_interval_sec: u64,
    pub update_downloaded_comics_interval_sec: u64,
    pub api_domain_mode: ApiDomainMode,
    pub custom_api_domain: String,
    pub should_download_cover: bool,
    /// 搜索页要屏蔽的标签：命中的漫画不展示
    #[serde(default)]
    pub blocked_tags: Vec<String>,
    /// 其中哪些是手动输入添加的（面板里单独一组展示，换设备/重启都还在）
    #[serde(default)]
    pub manual_blocked_tags: Vec<String>,
    /// 阅读器是否拆分成独立窗口
    pub split_reader: bool,
    /// 主窗口尺寸：换网格档位、用户拉伸窗口时由前端更新
    pub window_width: u32,
    pub window_height: u32,
    pub create_pdf_concurrency: usize,
    pub enable_merge_pdf: bool,
    /// 导出跳过模式
    pub export_skip_mode: ExportSkipMode,
    /// 界面语言
    pub language: Language,
}

// 读取或备份失败时，用默认值启动，但禁止自动保存和关窗写回覆盖原文件。
struct ReadOnlyConfig;

impl Config {
    pub fn new(app: &AppHandle) -> eyre::Result<Self> {
        let app_data_dir = app.path().app_data_dir()?;
        let config = Self::load_from_dir(&app_data_dir).unwrap_or_else(|err| {
            eprintln!("[config] 配置加载失败，本次只读使用默认配置：{err:#}");
            app.manage(ReadOnlyConfig);
            Self::default(&app_data_dir)
        });
        #[cfg(desktop)]
        let config = config.with_desktop_defaults(&Self::default(&app_data_dir));
        Ok(config)
    }

    // 在下载管理器创建信号量之前应用与移动端相同的默认策略。
    #[cfg(desktop)]
    fn with_desktop_defaults(mut self, defaults: &Self) -> Self {
        self.should_download_cover = true;
        self.chapter_concurrency = defaults.chapter_concurrency;
        self.img_concurrency = defaults.img_concurrency;
        self.create_pdf_concurrency = defaults.create_pdf_concurrency;
        self.chapter_download_interval_sec = defaults.chapter_download_interval_sec;
        self.img_download_interval_sec = defaults.img_download_interval_sec;
        self.download_all_favorites_interval_sec = defaults.download_all_favorites_interval_sec;
        self.update_downloaded_comics_interval_sec = defaults.update_downloaded_comics_interval_sec;
        self
    }

    fn load_from_dir(app_data_dir: &Path) -> eyre::Result<Self> {
        let path = app_data_dir.join("config.json");
        let config = match std::fs::read_to_string(&path) {
            Ok(text) => {
                // 已有配置可以直接使用时保留原文件，包括其他版本写入的额外字段。
                if let Ok(config) = serde_json::from_str(&text) {
                    return Ok(config);
                }
                match Self::try_merge_config(&text, app_data_dir) {
                    Some(config) => config,
                    None => return Self::recover_from_broken_file(&path, app_data_dir),
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(app_data_dir),
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                return Self::recover_from_broken_file(&path, app_data_dir);
            }
            Err(err) => return Err(err.into()),
        };
        config.write_to(&path)?;
        Ok(config)
    }

    pub fn save(&self, app: &AppHandle) -> eyre::Result<()> {
        eyre::ensure!(
            app.try_state::<ReadOnlyConfig>().is_none(),
            "启动时无法读取或备份配置，为保护原文件已暂停写入。请检查配置目录后重启"
        );
        self.write_to(&app.path().app_data_dir()?.join("config.json"))
    }

    fn write_to(&self, path: &Path) -> eyre::Result<()> {
        write_file_atomic(path, &serde_json::to_string_pretty(self)?)
    }

    fn recover_from_broken_file(path: &Path, app_data_dir: &Path) -> eyre::Result<Self> {
        let mut backup = app_data_dir.join("config.json.bak");
        if backup.is_file() {
            backup = app_data_dir.join(format!("config.json.{}.bak", uuid::Uuid::new_v4()));
        }
        std::fs::rename(path, &backup)?;
        eprintln!("[config] 配置文件解析失败，已备份为 {}", backup.display());
        let config = Self::default(app_data_dir);
        config.write_to(path)?;
        Ok(config)
    }

    pub fn get_api_domain(&self) -> String {
        match self.api_domain_mode {
            ApiDomainMode::Domain1 => API_DOMAIN_1.to_string(),
            ApiDomainMode::Domain2 => API_DOMAIN_2.to_string(),
            ApiDomainMode::Domain3 => API_DOMAIN_3.to_string(),
            ApiDomainMode::Domain4 => API_DOMAIN_4.to_string(),
            ApiDomainMode::Domain5 => API_DOMAIN_5.to_string(),
            ApiDomainMode::Domain6 => API_DOMAIN_6.to_string(),
            ApiDomainMode::Custom => {
                let custom = self.custom_api_domain.trim();
                if custom.is_empty() {
                    API_DOMAIN_1.to_string()
                } else {
                    custom.to_string()
                }
            }
        }
    }

    /// 缺失字段补默认值；返回 None 表示这份 JSON 本身已经读不出来了（调用方要备份坏文件）
    fn try_merge_config(config_string: &str, app_data_dir: &Path) -> Option<Config> {
        let mut json_value = serde_json::from_str::<serde_json::Value>(config_string).ok()?;
        let serde_json::Value::Object(ref mut map) = json_value else {
            return None;
        };
        let default_config_value = serde_json::to_value(Config::default(app_data_dir)).ok()?;
        let serde_json::Value::Object(default_map) = default_config_value else {
            return None;
        };
        for (key, value) in default_map {
            map.entry(key).or_insert(value);
        }
        serde_json::from_value(json_value).ok()
    }

    fn default(app_data_dir: &Path) -> Config {
        let cpu_core_num = std::thread::available_parallelism()
            .map(std::num::NonZero::get)
            .unwrap_or(1);

        Config {
            username: String::new(),
            password: String::new(),
            auto_login: true,
            download_dir: app_data_dir.join("漫画下载"),
            export_dir: app_data_dir.join("漫画导出"),
            download_format: DownloadFormat::default(),
            dir_fmt: "{comic_title}/{chapter_title}".to_string(),
            proxy_mode: ProxyMode::default(),
            proxy_host: "127.0.0.1".to_string(),
            proxy_port: 7890,
            enable_file_logger: true,
            chapter_concurrency: 3,
            chapter_download_interval_sec: 0,
            img_concurrency: 20,
            img_download_interval_sec: 0,
            download_all_favorites_interval_sec: 0,
            update_downloaded_comics_interval_sec: 0,
            api_domain_mode: ApiDomainMode::Domain1,
            custom_api_domain: API_DOMAIN_1.to_string(),
            should_download_cover: true,
            blocked_tags: Vec::new(),
            manual_blocked_tags: Vec::new(),
            split_reader: false,
            window_width: 780,
            window_height: 720,
            create_pdf_concurrency: cpu_core_num,
            enable_merge_pdf: true,
            export_skip_mode: ExportSkipMode::default(),
            language: Language::default(),
        }
    }
}

/// 界面语言：值与前端 i18n 的 Locale 一一对应
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
pub enum Language {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Type)]
pub enum ApiDomainMode {
    #[default]
    Domain1,
    Domain2,
    Domain3,
    Domain4,
    Domain5,
    Domain6,
    Custom,
}

impl<'de> Deserialize<'de> for ApiDomainMode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_stored_value(&raw))
    }
}

impl ApiDomainMode {
    /// 老配置可能存的是域名而不是 DomainN：能对上当前线路就映射过去，
    /// 认不出来的一律落回第一条线路，不要因为一个旧值把整份配置判成坏文件
    fn from_stored_value(raw: &str) -> Self {
        let raw = raw.trim();
        match raw {
            "Domain1" => Self::Domain1,
            "Domain2" => Self::Domain2,
            "Domain3" => Self::Domain3,
            "Domain4" => Self::Domain4,
            "Domain5" => Self::Domain5,
            "Domain6" => Self::Domain6,
            "Custom" => Self::Custom,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_1) => Self::Domain1,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_2) => Self::Domain2,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_3) => Self::Domain3,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_4) => Self::Domain4,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_5) => Self::Domain5,
            _ if raw.eq_ignore_ascii_case(API_DOMAIN_6) => Self::Domain6,
            _ => Self::Domain1,
        }
    }
}

/// 本地库存读取的目录
/// - 注意：这只是"看哪个目录"的视图偏好，由前端存在 localStorage 里，
#[derive(Default, Debug, Copy, Clone, PartialEq, Serialize, Deserialize, Type)]
pub enum LocalLibrarySource {
    /// 下载目录（正常下载的漫画）
    #[default]
    DownloadDir,
    /// 导出目录（只导出过 cbz、没有下载过的漫画）
    ExportDir,
}

/// 导出跳过模式
#[derive(Default, Debug, Copy, Clone, PartialEq, Serialize, Deserialize, Type)]
pub enum ExportSkipMode {
    /// 每次重新导出所有章节
    #[default]
    None,
    /// 跳过本地已存在的导出文件
    SkipExisting,
    /// 跳过曾导出过的章节（即使本地文件已删除）
    SkipExported,
}
#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "jmcomic-shelf-config-test-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_file_atomic_should_write_content_and_leave_no_tmp() {
        let dir = temp_dir();
        let path = dir.join("config.json");

        write_file_atomic(&path, "{\"a\":1}").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"a\":1}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_file_atomic_should_replace_existing_file() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        std::fs::write(&path, "old").unwrap();

        write_file_atomic(&path, "new").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(desktop)]
    #[test]
    fn desktop_uses_default_transfer_policy_and_preserves_paths() {
        let dir = std::path::Path::new("test");
        let defaults = Config::default(dir);
        let mut saved = Config::default(dir);
        saved.should_download_cover = false;
        saved.chapter_concurrency = 1;
        saved.img_concurrency = 1;
        saved.chapter_download_interval_sec = 20;
        saved.download_dir = dir.join("custom");
        let config = saved.with_desktop_defaults(&defaults);
        assert!(config.should_download_cover);
        assert_eq!(config.chapter_concurrency, defaults.chapter_concurrency);
        assert_eq!(config.img_concurrency, defaults.img_concurrency);
        assert_eq!(config.chapter_download_interval_sec, 0);
        assert_eq!(config.download_dir, dir.join("custom"));
    }

    #[test]
    fn failed_replace_keeps_destination_and_cleans_up() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        std::fs::create_dir(&path).unwrap();
        assert!(write_file_atomic(&path, "new").is_err());
        assert!(path.is_dir());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_preserves_valid_config_and_backs_up_invalid_json() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        let mut json = serde_json::to_value(Config::default(&dir)).unwrap();
        json["extra"] = serde_json::json!(true);
        let text = json.to_string();
        std::fs::write(&path, &text).unwrap();
        Config::load_from_dir(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

        std::fs::write(&path, "{").unwrap();
        Config::load_from_dir(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("config.json.bak")).unwrap(), "{");
        serde_json::from_slice::<Config>(&std::fs::read(&path).unwrap()).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_recovery_keeps_both_backups() {
        let dir = temp_dir();
        for text in ["first", "second"] {
            std::fs::write(dir.join("config.json"), text).unwrap();
            Config::load_from_dir(&dir).unwrap();
        }
        assert_eq!(std::fs::read_to_string(dir.join("config.json.bak")).unwrap(), "first");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_backup_preserves_broken_config() {
        let dir = temp_dir();
        let path = dir.join("config.json");
        std::fs::write(&path, "{").unwrap();
        std::fs::create_dir(dir.join("config.json.bak")).unwrap();
        assert!(Config::load_from_dir(&dir).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn try_merge_config_should_fill_defaults_but_reject_broken_json() {
        let app_data_dir = temp_dir();

        // 只缺字段：补默认值，用户的已有配置保留
        let merged = Config::try_merge_config("{\"username\":\"alice\"}", &app_data_dir)
            .expect("缺字段应该能合并");
        assert_eq!(merged.username, "alice");
        assert_eq!(merged.img_concurrency, Config::default(&app_data_dir).img_concurrency);

        // 连 JSON 都不是：交给调用方备份坏文件
        assert!(Config::try_merge_config("not json", &app_data_dir).is_none());
        assert!(Config::try_merge_config("[1,2,3]", &app_data_dir).is_none());

        let _ = std::fs::remove_dir_all(&app_data_dir);
    }

    #[test]
    fn api_domain_mode_should_fall_back_to_first_line_for_old_values() {
        // 当前线路名照常解析
        assert_eq!(
            serde_json::from_str::<ApiDomainMode>("\"Domain6\"").unwrap(),
            ApiDomainMode::Domain6
        );
        // 老配置里存的是域名时，认得出来就映射到对应线路
        assert_eq!(
            serde_json::from_str::<ApiDomainMode>("\"www.cdnhth.net\"").unwrap(),
            ApiDomainMode::Domain2
        );
        // 已下线的旧域名 / 完全不认识的值都落回第一条，且不报错
        assert_eq!(
            serde_json::from_str::<ApiDomainMode>("\"www.cdnzack.cc\"").unwrap(),
            ApiDomainMode::Domain1
        );
        assert_eq!(
            serde_json::from_str::<ApiDomainMode>("\"whatever\"").unwrap(),
            ApiDomainMode::Domain1
        );
    }

    #[test]
    fn empty_custom_api_domain_should_fall_back_to_first_line() {
        let app_data_dir = temp_dir();
        let mut config = Config::default(&app_data_dir);
        config.api_domain_mode = ApiDomainMode::Custom;
        config.custom_api_domain = String::new();
        assert_eq!(config.get_api_domain(), API_DOMAIN_1);
        let _ = std::fs::remove_dir_all(&app_data_dir);
    }
}
