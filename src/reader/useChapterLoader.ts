import { ref } from 'vue'
import { commands, type CommandError, type ReaderChapter } from '../bindings.ts'

// 一次提交同章的页数和切图信息，避免先按上章参数渲染，或迟到的响应覆盖新章节。
export function useChapterLoader(onError: (error: CommandError) => void, retryDelay?: number) {
  const blockNums = ref<number[]>([])
  const preparing = ref(false)
  const chapterFailed = ref(false)
  let generation = 0

  function cancelChapter() {
    generation++
    blockNums.value = []
    preparing.value = false
    chapterFailed.value = false
  }

  async function loadChapter(chapter?: ReaderChapter): Promise<boolean> {
    cancelChapter()
    if (!chapter) return false
    if (!chapter.online) return chapter.pageCount > 0
    const request = generation
    preparing.value = true
    let ready = false
    try {
      let count = chapter.pageCount
      if (!count) {
        let pages = await commands.prepareReaderChapter(chapter.token)
        if (request !== generation) return false
        if (retryDelay !== undefined && (pages.status === 'error' || !pages.data)) {
          await new Promise((resolve) => setTimeout(resolve, retryDelay))
          if (request !== generation) return false
          pages = await commands.prepareReaderChapter(chapter.token)
          if (request !== generation) return false
        }
        if (pages.status === 'error') {
          onError(pages.error)
          return false
        }
        count = pages.data
        if (count <= 0) return false
      }
      const blocks = await commands.readerPageBlockNums(chapter.token)
      if (request !== generation) return false
      if (blocks.status === 'error') {
        onError(blocks.error)
        return false
      }
      if (blocks.data.length !== count) return false
      chapter.pageCount = count
      blockNums.value = blocks.data
      ready = true
      return true
    } catch (error) {
      if (request === generation) console.error(error)
      return false
    } finally {
      if (request === generation) {
        chapterFailed.value = !ready
        preparing.value = false
      }
    }
  }

  return { blockNums, preparing, chapterFailed, cancelChapter, loadChapter }
}
