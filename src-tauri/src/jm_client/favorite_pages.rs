use std::future::Future;

use eyre::WrapErr;
use tokio::task::JoinSet;
use tracing::Instrument;

use super::JmClient;
use crate::responses::{ComicInFavoriteRespData, GetFavoriteRespData};
use crate::types::FavoriteSort;
use crate::utils::page_count;

const PAGE_CONCURRENCY: usize = 5;

impl JmClient {
    /// 复用已请求的第一页，索引、批量下载和收藏列表统一按服务端页码合并。
    pub async fn collect_favorites(
        &self,
        folder_id: i64,
        sort: FavoriteSort,
        first: GetFavoriteRespData,
    ) -> eyre::Result<Vec<ComicInFavoriteRespData>> {
        let total = first.total.parse::<i64>().wrap_err("解析收藏总数失败")?;
        collect_pages(first.list, page_count(total, first.count), |page| {
            let client = self.clone();
            let sort = sort.clone();
            async move {
                Ok(client
                    .get_favorite_folder(folder_id, page, sort)
                    .await?
                    .list)
            }
        })
        .await
    }
}

/// 只创建正在请求的任务。任一页失败时丢弃整批结果，避免把部分列表当成完整索引。
async fn collect_pages<T, F>(
    mut first: Vec<T>,
    count: i64,
    fetch: impl Fn(i64) -> F,
) -> eyre::Result<Vec<T>>
where
    T: Send + 'static,
    F: Future<Output = eyre::Result<Vec<T>>> + Send + 'static,
{
    let mut tasks = JoinSet::new();
    let mut remaining = 2..=count;
    let mut pages = Vec::new();
    loop {
        while tasks.len() < PAGE_CONCURRENCY {
            let Some(page) = remaining.next() else { break };
            let request = fetch(page);
            tasks.spawn(async move { (page, request.await) }.in_current_span());
        }
        let Some(result) = tasks.join_next().await else {
            break;
        };
        let (page, items) = result?;
        pages.push((page, items?));
    }

    pages.sort_unstable_by_key(|(page, _)| *page);
    for (_, items) in pages {
        first.extend(items);
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn merges_pages_in_order_and_bounds_in_flight_work() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let active = Arc::new(AtomicUsize::new(0));
        let items = collect_pages(vec![1], 14, |page| {
            let active = active.clone();
            assert!(active.fetch_add(1, Ordering::SeqCst) < PAGE_CONCURRENCY);
            async move {
                if page % 2 == 0 {
                    tokio::task::yield_now().await;
                }
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(vec![page])
            }
        })
        .await
        .unwrap();
        assert_eq!(items, (1..=14).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn rejects_incomplete_results() {
        let result = collect_pages(vec![1], 3, |page| async move {
            eyre::ensure!(page != 2, "page failed");
            Ok(vec![page])
        })
        .await;
        assert!(result.is_err());
    }
}
