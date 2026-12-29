//! 本地数据统计与备份：收藏索引 / 标签索引 / 画廊。

use std::{fs, path::PathBuf};

use eyre::{eyre, WrapErr};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};

use crate::{
    errors::{CommandError, CommandResult},
    favorites_index,
    gallery,
    temp_favorites::{self, TempFavoriteInput},
};

#[derive(Debug, Default, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DataStats {
    pub favorites_bytes: u64,
    pub favorites_count: u32,
    pub tags_bytes: u64,
    pub tags_count: u32,
    pub gallery_bytes: u64,
    pub gallery_count: u32,
    pub temp_favorites_bytes: u64,
    pub temp_favorites_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackupComic {
    id: i64,
    name: String,
    author: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FavoritesBackup {
    version: u32,
    comics: Vec<BackupComic>,
}

fn tags_path(app: &AppHandle) -> eyre::Result<PathBuf> {
    Ok(favorites_index::index_dir(app)?.join("comic-tags.json"))
}

/// 一个账号的「全部」收藏备份：保留索引里的顺序，不跨账号合并
struct AccountBackup {
    uid: String,
    comics: Vec<BackupComic>,
}

fn account_backups(app: &AppHandle) -> eyre::Result<(u64, Vec<AccountBackup>)> {
    let dir = favorites_index::index_dir(app)?;
    let mut bytes = 0_u64;
    let mut backups = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(uid) = name.strip_prefix("favorites-index-").and_then(|rest| rest.strip_suffix(".json")) else {
            continue;
        };
        if uid.is_empty() {
            continue;
        }
        let path = entry.path();
        bytes += entry.metadata().map(|meta| meta.len()).unwrap_or(0);
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        // 「全部」层就是该账号的所有收藏，自建收藏夹里的漫画也会包含在这一层
        let Some(list) = value.get("0").and_then(|folder| folder.get("comics")).and_then(|comics| comics.as_array()) else {
            continue;
        };
        let comics = list
            .iter()
            .filter_map(|comic| {
                let id = comic.get("id").and_then(|id| id.as_i64())?;
                Some(BackupComic {
                    id,
                    name: comic.get("name").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                    author: comic.get("author").and_then(|v| v.as_str()).unwrap_or_default().to_string(),
                })
            })
            .collect();
        backups.push(AccountBackup { uid: uid.to_string(), comics });
    }
    Ok((bytes, backups))
}

fn publish(app: &AppHandle, name: &str, bytes: &[u8]) -> eyre::Result<String> {
    #[cfg(target_os = "android")]
    let dir = app.path().app_data_dir()?.join("backups");
    #[cfg(not(target_os = "android"))]
    let dir = app.path().download_dir().wrap_err("获取系统下载目录失败")?;
    fs::create_dir_all(&dir)?;
    // 在目标目录内提交，写入失败时保留上一次导出的备份。
    #[cfg(target_os = "android")]
    let path = dir.join(format!("{}-{name}", uuid::Uuid::new_v4()));
    #[cfg(not(target_os = "android"))]
    let path = dir.join(name);
    crate::utils::write_bytes_atomic(&path, bytes).wrap_err("写入备份文件失败")?;
    #[cfg(target_os = "android")]
    if let Some(published) = crate::commands::zip_export::downloads::publish_to_downloads(
        &path, name, "禁漫书架",
    ) {
        if published != path.to_string_lossy() {
            let _ = fs::remove_file(&path);
        }
        return Ok(published);
    }
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
#[specta::specta]
pub fn get_data_stats(app: AppHandle) -> CommandResult<DataStats> {
    let _ = favorites_index::index_dir(&app);
    let gallery_stats = gallery::stats(&app).map_err(|err| CommandError::from("统计画廊占用失败", err))?;
    let (favorites_bytes, backups) = account_backups(&app).map_err(|err| CommandError::from("统计收藏索引失败", err))?;
    let favorites_count = u32::try_from(backups.iter().map(|backup| backup.comics.len()).sum::<usize>()).unwrap_or(u32::MAX);
    let tags = tags_path(&app).map_err(|err| CommandError::from("统计标签索引失败", err))?;
    let tags_bytes = fs::metadata(&tags).map(|meta| meta.len()).unwrap_or(0);
    let tags_count = fs::read_to_string(&tags)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| value.as_object().map(|map| u32::try_from(map.len()).unwrap_or(u32::MAX)))
        .unwrap_or(0);
    let temp_favorites = temp_favorites::stats(&app);
    Ok(DataStats {
        favorites_bytes,
        favorites_count,
        tags_bytes,
        tags_count,
        gallery_bytes: gallery_stats.0,
        gallery_count: gallery_stats.1,
        temp_favorites_bytes: temp_favorites.0,
        temp_favorites_count: temp_favorites.1,
    })
}

#[tauri::command]
#[specta::specta]
pub fn export_favorites_backup(app: AppHandle) -> CommandResult<Vec<String>> {
    let (_, backups) = account_backups(&app).map_err(|err| CommandError::from("导出收藏索引失败", err))?;
    let mut paths = Vec::new();
    for AccountBackup { uid, comics } in backups {
        let backup = FavoritesBackup { version: 1, comics };
        let text = serde_json::to_string_pretty(&backup).map_err(|err| CommandError::from("导出收藏索引失败", err))?;
        let name = format!("favorites-backup-{uid}.json");
        paths.push(publish(&app, &name, text.as_bytes()).map_err(|err| CommandError::from("导出收藏索引失败", err))?);
    }
    Ok(paths)
}

#[tauri::command]
#[specta::specta]
pub fn export_tags_backup(app: AppHandle) -> CommandResult<String> {
    let tags_path = tags_path(&app).map_err(|err| CommandError::from("导出标签索引失败", err))?;
    let bytes = fs::read(tags_path).map_err(|err| CommandError::from("导出标签索引失败", err))?;
    publish(&app, "comic-tags.json", &bytes).map_err(|err| CommandError::from("导出标签索引失败", err))
}

#[tauri::command]
#[specta::specta]
pub fn export_gallery_backup(app: AppHandle) -> CommandResult<String> {
    let bytes = gallery::zip_archive(&app).map_err(|err| CommandError::from("导出画廊失败", err))?;
    publish(&app, "gallery-backup.zip", &bytes).map_err(|err| CommandError::from("导出画廊失败", err))
}


#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TempFavoritesBackup {
    version: u32,
    comics: Vec<BackupComic>,
}


#[tauri::command]
#[specta::specta]
pub fn export_favorite_groups_backup(app: AppHandle, text: String) -> CommandResult<String> {
    publish(&app, "favorite-groups-backup.json", text.as_bytes())
        .map_err(|err| CommandError::from("导出收藏分组失败", err))
}

#[tauri::command]
#[specta::specta]
pub fn read_text_file(app: AppHandle, path: String) -> CommandResult<String> {
    read_import_file(&app, &path).map_err(|err| CommandError::from("读取备份文件失败", err))
}
#[tauri::command]
#[specta::specta]
pub fn export_temp_favorites_backup(app: AppHandle) -> CommandResult<String> {
    let entries = temp_favorites::backup_entries(&app)
        .map_err(|err| CommandError::from("导出临时收藏夹失败", err))?;
    let backup = TempFavoritesBackup {
        version: 1,
        comics: entries
            .into_iter()
            .map(|entry| BackupComic { id: entry.id, name: entry.name, author: entry.author })
            .collect(),
    };
    let text = serde_json::to_string_pretty(&backup)
        .map_err(|err| CommandError::from("导出临时收藏夹失败", err))?;
    publish(&app, "temp-favorites-backup.json", text.as_bytes())
        .map_err(|err| CommandError::from("导出临时收藏夹失败", err))
}

fn parse_temp_favorites(text: &str) -> eyre::Result<Vec<TempFavoriteInput>> {
    let backup: TempFavoritesBackup = serde_json::from_str(text).wrap_err("备份格式不正确")?;
    if backup.version != 1 {
        return Err(eyre!("不支持的备份版本"));
    }
    Ok(backup
        .comics
        .into_iter()
        .filter(|comic| comic.id > 0)
        .map(|comic| TempFavoriteInput { id: comic.id, name: comic.name, author: comic.author })
        .collect())
}

#[tauri::command]
#[specta::specta]
pub fn import_temp_favorites_backup(app: AppHandle, text: String) -> CommandResult<usize> {
    let entries = parse_temp_favorites(&text).map_err(|err| CommandError::from("导入临时收藏夹失败", err))?;
    temp_favorites::merge_entries(&app, entries).map_err(|err| CommandError::from("导入临时收藏夹失败", err))
}

fn read_import_file(app: &AppHandle, path: &str) -> eyre::Result<String> {
    let file = PathBuf::from(path);
    let text = fs::read_to_string(&file).wrap_err("读取备份文件失败")?;
    if let Ok(cache) = app.path().app_cache_dir() {
        if file.starts_with(&cache) {
            let _ = fs::remove_file(&file);
        }
    }
    Ok(text)
}

#[tauri::command]
#[specta::specta]
pub fn import_favorites_backup_path(app: AppHandle, path: String) -> CommandResult<usize> {
    let text = read_import_file(&app, &path).map_err(|err| CommandError::from("导入收藏索引失败", err))?;
    let entries = parse_favorites(&text).map_err(|err| CommandError::from("导入收藏索引失败", err))?;
    temp_favorites::merge_entries(&app, entries).map_err(|err| CommandError::from("导入收藏索引失败", err))
}

#[tauri::command]
#[specta::specta]
pub fn import_temp_favorites_backup_path(app: AppHandle, path: String) -> CommandResult<usize> {
    let text = read_import_file(&app, &path).map_err(|err| CommandError::from("导入临时收藏夹失败", err))?;
    let entries = parse_temp_favorites(&text).map_err(|err| CommandError::from("导入临时收藏夹失败", err))?;
    temp_favorites::merge_entries(&app, entries).map_err(|err| CommandError::from("导入临时收藏夹失败", err))
}
fn parse_favorites(text: &str) -> eyre::Result<Vec<TempFavoriteInput>> {
    let backup: FavoritesBackup = serde_json::from_str(text).wrap_err("备份格式不正确")?;
    if backup.version != 1 {
        return Err(eyre!("不支持的备份版本"));
    }
    Ok(backup
        .comics
        .into_iter()
        .filter(|comic| comic.id > 0)
        .map(|comic| TempFavoriteInput { id: comic.id, name: comic.name, author: comic.author })
        .collect())
}

#[tauri::command]
#[specta::specta]
pub fn import_favorites_backup(app: AppHandle, text: String) -> CommandResult<usize> {
    let entries = parse_favorites(&text).map_err(|err| CommandError::from("导入收藏索引失败", err))?;
    temp_favorites::merge_entries(&app, entries).map_err(|err| CommandError::from("导入收藏索引失败", err))
}



