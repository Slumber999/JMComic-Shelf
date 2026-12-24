use std::{collections::HashSet, fs, path::PathBuf, sync::LazyLock};

use eyre::WrapErr;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager};

use crate::{
    errors::{CommandError, CommandResult},
    responses::{CategoryRespData, CategorySubRespData},
    types::{Comic, ComicInFavorite},
};

const FILE_NAME: &str = "temp-favorites.json";
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct TempFile {
    version: u32,
    comics: Vec<Comic>,
}

impl Default for TempFile {
    fn default() -> Self {
        Self {
            version: VERSION,
            comics: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TempFavoriteInput {
    pub id: i64,
    pub name: String,
    pub author: String,
}

/// 导出用：只保留 id / 名称 / 作者，和收藏索引备份同构
pub fn backup_entries(app: &AppHandle) -> eyre::Result<Vec<TempFavoriteInput>> {
    let file = load(app)?;
    Ok(file
        .comics
        .iter()
        .map(|comic| TempFavoriteInput {
            id: comic.id,
            name: if comic.name.is_empty() {
                format!("JM{}", comic.id)
            } else {
                comic.name.clone()
            },
            author: comic.author.join("、"),
        })
        .collect())
}

/// 数据页统计：文件字节数 + 条目数
pub fn stats(app: &AppHandle) -> (u64, u32) {
    let bytes = path(app)
        .ok()
        .and_then(|path| fs::metadata(path).ok())
        .map_or(0, |meta| meta.len());
    let count = u32::try_from(load_for_display(app).comics.len()).unwrap_or(u32::MAX);
    (bytes, count)
}
static LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn path(app: &AppHandle) -> eyre::Result<PathBuf> {
    Ok(app
        .path()
        .app_data_dir()
        .wrap_err("获取应用数据目录失败")?
        .join(FILE_NAME))
}

fn load(app: &AppHandle) -> eyre::Result<TempFile> {
    crate::utils::read_json_or_default(&path(app)?)
}

fn load_for_display(app: &AppHandle) -> TempFile {
    load(app).unwrap_or_else(|err| {
        tracing::error!(message = ?err, "读取临时收藏夹失败");
        TempFile::default()
    })
}

fn save(app: &AppHandle, file: &TempFile) -> eyre::Result<()> {
    let text = serde_json::to_string_pretty(file)?;
    crate::utils::write_file_atomic(&path(app)?, &text).wrap_err("写入临时收藏夹失败")
}

fn to_in_favorite(comic: &Comic) -> ComicInFavorite {
    ComicInFavorite {
        id: comic.id,
        author: comic.author.join("、"),
        description: if comic.description.is_empty() {
            None
        } else {
            Some(comic.description.clone())
        },
        name: if comic.name.is_empty() {
            format!("JM{}", comic.id)
        } else {
            comic.name.clone()
        },
        latest_ep: None,
        latest_ep_aid: None,
        image: String::new(),
        category: CategoryRespData::default(),
        category_sub: CategorySubRespData::default(),
        is_downloaded: comic.is_downloaded.unwrap_or(false),
        is_exported: false,
        comic_download_dir: comic.comic_download_dir.clone().unwrap_or_default(),
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_temp_favorites(app: AppHandle) -> Vec<ComicInFavorite> {
    let _guard = LOCK.lock();
    load_for_display(&app)
        .comics
        .iter()
        .map(to_in_favorite)
        .collect()
}

#[tauri::command]
#[specta::specta]
pub fn add_temp_favorite(app: AppHandle, comic: Comic) -> CommandResult<()> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    file.comics.retain(|item| item.id != comic.id);
    file.comics.insert(0, comic);
    save(&app, &file).map_err(|err| CommandError::from("收藏到临时收藏夹失败", err))
}

#[tauri::command]
#[specta::specta]
pub fn remove_temp_favorite(app: AppHandle, comic_id: i64) -> CommandResult<()> {
    let _guard = LOCK.lock();
    let mut file = load(&app).map_err(|err| CommandError::from("读取临时收藏夹失败", err))?;
    let before = file.comics.len();
    file.comics.retain(|item| item.id != comic_id);
    if file.comics.len() == before {
        return Ok(());
    }
    save(&app, &file).map_err(|err| CommandError::from("从临时收藏夹移除失败", err))
}

/// 合并导入条目：按 id 去重，返回新增数量
pub fn merge_entries(app: &AppHandle, entries: Vec<TempFavoriteInput>) -> eyre::Result<usize> {
    let _guard = LOCK.lock();
    let mut file = load(app)?;
    let added = append_unique(&mut file.comics, entries);
    if added > 0 {
        save(app, &file)?;
    }
    Ok(added)
}

fn append_unique(comics: &mut Vec<Comic>, entries: Vec<TempFavoriteInput>) -> usize {
    let before = comics.len();
    let mut known: HashSet<_> = comics.iter().map(|item| item.id).collect();
    for entry in entries {
        if !known.insert(entry.id) {
            continue;
        }
        let author = if entry.author.trim().is_empty() {
            Vec::new()
        } else {
            vec![entry.author]
        };
        comics.push(Comic {
            id: entry.id,
            name: entry.name,
            author,
            ..Default::default()
        });
    }
    comics.len() - before
}

/// 导入收藏索引：只合并进临时收藏夹，按 id 去重，不向官方发任何请求
#[tauri::command]
#[specta::specta]
pub fn import_temp_favorites(
    app: AppHandle,
    entries: Vec<TempFavoriteInput>,
) -> CommandResult<usize> {
    merge_entries(&app, entries).map_err(|err| CommandError::from("导入临时收藏夹失败", err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_preserves_order_and_first_occurrence() {
        let mut comics = vec![Comic {
            id: 2,
            ..Default::default()
        }];
        let entries = [2, 4, 4, 1]
            .into_iter()
            .enumerate()
            .map(|(i, id)| TempFavoriteInput {
                id,
                name: i.to_string(),
                author: " ".into(),
            })
            .collect();
        assert_eq!(append_unique(&mut comics, entries), 2);
        assert_eq!(comics.iter().map(|c| c.id).collect::<Vec<_>>(), [2, 4, 1]);
        assert_eq!(comics[1].name, "1");
        assert!(comics[1].author.is_empty());
    }
}
