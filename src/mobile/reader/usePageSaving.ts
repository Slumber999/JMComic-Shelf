import type { Ref } from 'vue'
import { useMessage } from 'naive-ui'
import { commands, type ReaderChapter } from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { readAsBase64, type usePageCanvas } from './usePageCanvas.ts'

interface SaveOptions {
  currentChapter: Readonly<Ref<ReaderChapter | undefined>>
  comicId: Readonly<Ref<number>>
  comicTitle: Readonly<Ref<string>>
  pageUrls: Readonly<Ref<string[]>>
  savePage: Ref<number>
  saveSheetShowing: Ref<boolean>
  pageSrc: (index: number, url: string) => string
  canvas: ReturnType<typeof usePageCanvas>
}

export function usePageSaving(options: SaveOptions) {
  const { currentChapter, comicId, comicTitle, pageUrls, savePage, saveSheetShowing, pageSrc } = options
  const { blockNumAt, canvasPngBase64 } = options.canvas
  const { t } = useI18n()
  const message = useMessage()

  async function collectCurrentPage() {
    const chapter = currentChapter.value
    const index = savePage.value
    saveSheetShowing.value = false
    if (chapter === undefined) {
      return
    }
    try {
      const args = [
        chapter.token, index, comicId.value, comicTitle.value, chapter.chapterId, chapter.title, index,
      ] as const
      const sliced = blockNumAt(index) > 1
      const png = sliced ? await canvasPngBase64(index) : undefined
      if (sliced && png === undefined) {
        message.error(t('mobile.collectGalleryFailed'))
        return
      }
      const result = png === undefined
        ? await commands.galleryAddPage(...args)
        : await commands.galleryAddPagePng(...args, png)
      if (result.status === 'error') {
        showError(result.error)
        return
      }
      message.success(t('mobile.collectedToGallery'))
    } catch (error) {
      console.error(error)
      message.error(t('mobile.collectGalleryFailed'))
    }
  }

  async function savePageToGallery() {
    const index = savePage.value
    const url = pageUrls.value[index] ?? ''
    saveSheetShowing.value = false
    if (url === '') {
      return
    }
    const bridge = (window as Window & {
      JMGallery?: { saveImage?: (base64: string, mime: string, name: string) => string }
    }).JMGallery
    if (bridge?.saveImage === undefined) {
      message.warning(t('mobile.saveUnsupported'))
      return
    }
    try {
      let base64: string
      let mime: string
      let ext: string
      if (blockNumAt(index) > 1) {
        const png = await canvasPngBase64(index)
        if (png === undefined) {
          message.error(t('mobile.saveFailed'))
          return
        }
        base64 = png
        mime = 'image/png'
        ext = 'png'
      } else {
        const response = await fetch(pageSrc(index, url))
        if (!response.ok) throw new Error(String(response.status))
        const blob = await response.blob()
        if (!blob.size || (blob.type && !blob.type.startsWith('image/'))) throw new Error('无效图片')
        base64 = await readAsBase64(blob)
        mime = blob.type === '' ? 'image/jpeg' : blob.type
        ext = mime.includes('png') ? 'png' : mime.includes('webp') ? 'webp' : 'jpg'
      }
      const title = (currentChapter.value?.title ?? comicTitle.value ?? 'page').replace(/[\\/:*?"<>|]/g, '_')
      const name = title + '_' + (index + 1) + '.' + ext
      const result = bridge.saveImage(base64, mime, name)
      if (result === 'ok') {
        message.success(t('mobile.saveSuccess'))
      } else {
        message.error(t('mobile.saveFailed'))
      }
    } catch (error) {
      console.error(error)
      message.error(t('mobile.saveFailed'))
    }
  }

  return { collectCurrentPage, savePageToGallery }
}
