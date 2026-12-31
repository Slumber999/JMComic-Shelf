import { computed, ref, type Ref } from 'vue'
import { useMessage } from 'naive-ui'
import type { Comic } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import { enqueuePdf } from '../../pdfTasks.ts'
import { useStore } from '../../store.ts'
import type LocalPdfSheet from '../components/LocalPdfSheet.vue'
import { useZipExport } from '../useZipExport.ts'

interface ExportOptions {
  orderedComics: Readonly<Ref<Comic[]>>
  selectedIds: Readonly<Ref<Set<number>>>
  deleting: Readonly<Ref<boolean>>
  exit: () => void
}

export function useLocalExports({ orderedComics, selectedIds, deleting, exit }: ExportOptions) {
  const store = useStore()
  const { t } = useI18n()
  const message = useMessage()
  const pdfSheet = ref<InstanceType<typeof LocalPdfSheet>>()
  const {
    exporting: zipExporting,
    done: zipDone,
    total: zipTotal,
    exportZip,
  } = useZipExport()
  /// 选中漫画导出 PDF：落点和 zip 一样（后端下载目录 / 安卓公共 Download）
  const pdfExporting = ref(false)
  const pdfDone = ref(0)
  const pdfTotal = ref(0)
  const busy = computed(() => deleting.value || zipExporting.value || pdfExporting.value)

  function selectedComics() {
    return orderedComics.value.filter(comic => selectedIds.value.has(comic.id))
  }

  async function exportSelectedPdf() {
    if (busy.value || !selectedIds.value.size || !pdfSheet.value) return
    const targets = selectedComics()
    if (targets.length === 0) {
      exit()
      return
    }
    const source = store.localLibrarySource
    const jobs = []
    pdfExporting.value = true
    pdfTotal.value = targets.length
    pdfDone.value = 0
    try {
      for (const comic of targets) {
        const choice = await pdfSheet.value?.pickPdfChapters(comic)
        if (!choice) break
        jobs.push({ name: comic.name, split: choice.split, job: enqueuePdf(comic, { source, ...choice }) })
        pdfDone.value++
      }
    } finally {
      pdfExporting.value = false
    }
    if (!jobs.length) return
    exit()
    message.info(t('exportProgress.pdfQueued'))
    let exported = 0
    let failed = 0
    let lastPath = ''
    let lastSplit = false
    let lastName = ''
    let fileCount = 0
    for (const { job, name, split } of jobs) {
      const result = await job
      if (result.status === 'error') {
        if (result.error.code !== 'pdf_cancelled') failed++
      } else {
        exported++
        lastPath = result.data[result.data.length - 1] ?? ''
        lastSplit = split
        lastName = name
        fileCount += result.data.length
      }
    }

    // 和 zip 同一套提示：说明落到了 下载/{name}，还是应用下载目录的完整路径
    const publicPrefix = 'Download/'
    const publicName = lastPath.startsWith(publicPrefix) ? lastPath.slice(publicPrefix.length) : ''
    const index = Math.max(lastPath.lastIndexOf('/'), lastPath.lastIndexOf('\\'))
    const folder = index > 0 ? lastPath.slice(0, index) : lastPath
    const parts: string[] = []
    if (exported > 0) {
      parts.push(
        lastSplit && publicName
          ? t('mobile.pdfSplitDone', { count: fileCount, name: lastName })
          : publicName
            ? t('mobile.pdfSavedDownloads', { count: exported, name: publicName })
            : t('mobile.pdfSaved', { count: exported, path: folder }),
      )
    }
    if (failed > 0) {
      parts.push(t('mobile.pdfSaveFailed', { count: failed }))
    }
    if (!parts.length) return
    const summary = parts.join('，')
    if (failed > 0) {
      message.warning(summary, { duration: 10000 })
    } else {
      message.success(summary, { duration: 10000 })
    }
  }

  async function exportSelectedZip() {
    if (busy.value || !selectedIds.value.size) return
    const targets = selectedComics()
    if (targets.length === 0) {
      exit()
      return
    }
    const result = await exportZip(targets, store.localLibrarySource)
    if (result.exported > 0) {
      exit()
    }
  }

  return {
    busy, pdfSheet, pdfExporting, pdfDone, pdfTotal, exportSelectedPdf,
    zipExporting, zipDone, zipTotal, exportSelectedZip,
  }
}
