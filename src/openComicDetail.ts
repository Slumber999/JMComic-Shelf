import { commands } from './bindings.ts'
import { showError } from './errors.ts'
import { useStore } from './store.ts'

export async function openComicDetail(comicId: number): Promise<boolean> {
  const store = useStore()
  if (store.detailRequest?.id === comicId && !store.detailRequest.failed) return false
  const local = store.downloadedComics.find((comic) => comic.id === comicId && comic.chapterInfos?.length)
  if (!navigator.onLine && local) {
    store.pickComic(local)
    return true
  }

  // 先打开抽屉。关闭、换书或跳到小说都会让这次请求失效。
  store.detailRequest = { id: comicId, failed: false }
  const request = store.detailRequest
  store.currentTabName = 'chapter'
  try {
    const result = await commands.getComic(comicId)
    if (store.detailRequest !== request) return false
    if (result.status === 'ok') {
      store.pickComic(result.data)
      return true
    }
    request.failed = true
    showError(result.error)
  } catch (error) {
    if (store.detailRequest === request) {
      request.failed = true
      console.error(error)
    }
  }
  return false
}
