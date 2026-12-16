import { commands } from './bindings.ts'
import { showError } from './errors.ts'
import { useStore } from './store.ts'

/// 打开漫画详情页的唯一入口：先按 id 取完整详情再切换页签。
export async function openComicDetail(comicId: number): Promise<boolean> {
  const store = useStore()
  // 离线时本地库存已经握着完整详情，直接打开，别先等一个必然超时的请求
  const local = store.downloadedComics.find((comic) => comic.id === comicId)
  if (!navigator.onLine && local !== undefined && (local.chapterInfos?.length ?? 0) > 0) {
    store.pickComic(local)
    return true
  }
  const result = await commands.getComic(comicId)
  if (result.status === 'error') {
    showError(result.error)
    return false
  }
  store.pickComic(result.data)
  return true
}
