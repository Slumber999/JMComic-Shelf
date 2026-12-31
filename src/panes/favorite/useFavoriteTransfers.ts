import type { Ref } from 'vue'
import { useMessage } from 'naive-ui'
import { commands } from '../../bindings.ts'
import { enqueuePdf } from '../../pdfTasks.ts'
import { useI18n } from '../../i18n.ts'
import { showError } from '../../errors.ts'

export function useFavoriteTransfers(
  selectedIds: Ref<Set<number>>,
  busy: Ref<boolean>,
  metadata: () => Record<number, { name: string }>,
) {
  const { t } = useI18n()
  const message = useMessage()

  async function handleAction(key: 'download' | 'export-cbz' | 'export-pdf') {
    if (busy.value || !selectedIds.value.size) return
    const comicIds = [...selectedIds.value]
    if (key === 'export-pdf') {
      const names = metadata()
      const jobs = comicIds.map(id => enqueuePdf({ id, name: names[id]?.name || 'JM' + id }))
      message.info(t('exportProgress.pdfQueued'))
      selectedIds.value.clear()
      const results = await Promise.all(jobs)
      const failed = results.filter(result => result.status === 'error' && result.error.code !== 'pdf_cancelled').length
      const completed = results.filter(result => result.status === 'ok').length
      if (failed) message.warning(t('mobile.pdfFailed', { count: failed }))
      else if (completed) message.success(t('mobile.pdfExported', { count: completed }))
      return
    }

    busy.value = true
    try {
      if (key === 'download') await downloadSelected(comicIds)
      else if (key === 'export-cbz') await exportCbz(comicIds)
    } finally {
      busy.value = false
    }
  }

  async function downloadSelected(comicIds: number[]) {
    let created = 0
    let alreadyDownloaded = 0
    let failed = 0

    for (const comicId of comicIds) {
      const result = await commands.downloadComic(comicId)
      if (result.status === 'ok') {
        created += 1
      } else if (result.error.code === 'already-downloaded') {
        alreadyDownloaded += 1
      } else {
        failed += 1
        console.error(result.error)
      }
    }

    const parts = [t('favorite.createdTasks', { created })]
    if (alreadyDownloaded > 0) {
      parts.push(t('favorite.allDownloaded', { count: alreadyDownloaded }))
    }
    if (failed > 0) {
      parts.push(t('favorite.failedCount', { count: failed }))
    }
    message.success(parts.join('，'), { duration: 8000 })
  }

  async function exportCbz(comicIds: number[]) {
    const result = await commands.exportCbzWithoutDownload(comicIds)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
      return
    }

    message.success(t('favorite.exportedMsg', { count: comicIds.length }), { duration: 8000 })
  }

  return { handleAction }
}
