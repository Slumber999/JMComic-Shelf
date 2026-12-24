import {
  commands,
  type Comic,
  type CommandError,
  type ExportPdfEvent,
  type LocalLibrarySource,
  type Result,
} from './bindings.ts'
import type { ExportProgressData } from './types.ts'
import { t } from './i18n.ts'
import { useStore } from './store.ts'

type Book = Comic | Pick<Comic, 'id' | 'name'>
type Options = { ids?: number[]; source?: LocalLibrarySource; split?: boolean }
type PdfResult = Result<string[], CommandError>

// 逐本处理，避免多本漫画的临时图片和 PDF 编码同时占用内存。
let sequence = 0
let tail = Promise.resolve()

export function enqueuePdf(book: Book, { ids, source, split = false }: Options = {}): Promise<PdfResult> {
  const rows = useStore().exportProgresses
  const uuid = `pdf-${Date.now()}-${++sequence}`
  rows.set(uuid, {
    uuid,
    comicTitle: book.name,
    comicId: book.id,
    exportType: 'pdf',
    state: 'Processing',
    queued: true,
    current: 0,
    total: ids?.length || ('chapterInfos' in book ? book.chapterInfos.length : 0),
    percentage: 0,
    indicator: t('mobile.taskQueued'),
  })
  const row = rows.get(uuid)!

  async function run(): Promise<PdfResult> {
    if (source) return commands.exportComicPdf(book.id, source, ids ?? [], split, uuid)
    const result = 'chapterInfos' in book ? { status: 'ok' as const, data: book } : await commands.getComic(book.id)
    if (result.status === 'error') return result
    const comic = result.data
    row.comicTitle = comic.name
    const exported = ids ? await commands.exportPdfChapters(comic, ids, uuid) : await commands.exportPdf(comic, uuid)
    return exported.status === 'error' ? exported : { status: 'ok', data: [] }
  }

  const job = tail.then(async (): Promise<PdfResult> => {
    row.queued = false
    row.indicator = t('exportProgress.pdfCreating')
    let result: PdfResult
    try {
      result = await run()
    } catch (error) {
      result = {
        status: 'error',
        error: { code: 'pdf_export', err_title: t('exportProgress.pdfCreateFailed'), message: String(error) },
      }
    }
    // 等文件真正写入目标目录才结束，同一行覆盖准备图片、创建及合并三个阶段。
    if (result.status === 'ok') {
      row.state = 'End'
      row.current = row.total
      row.percentage = 100
      row.indicator = t('exportProgress.pdfCreateCompleted')
    } else {
      row.state = 'Error'
      row.indicator = result.error.message || t('exportProgress.pdfCreateFailed')
    }
    return result
  })
  tail = job.then(
    () => {},
    () => {},
  )
  return job
}

export function updatePdf(rows: Map<string, ExportProgressData>, event: ExportPdfEvent) {
  const row = rows.get(event.data.uuid)
  if (!row || row.exportType !== 'pdf') return
  if (event.event === 'CreateEnd' || event.event === 'MergeEnd') {
    row.chapterExportDir = event.data.chapterExportDir
    return
  }
  if (row.state !== 'Processing') return
  switch (event.event) {
    case 'CreateStart':
      row.total = event.data.total
      row.comicTitle = event.data.comicTitle
      break
    case 'Images': {
      const { current, total } = event.data
      row.indicator = t('exportProgress.pdfImages', { current, total })
      row.percentage = Math.max(
        row.percentage,
        Math.min(99, ((row.current + (0.9 * current) / Math.max(1, total)) * 100) / Math.max(1, row.total)),
      )
      break
    }
    case 'CreateProgress':
      row.current = Math.max(row.current, event.data.current)
      row.percentage = Math.max(row.percentage, Math.min(99, (row.current * 100) / Math.max(1, row.total)))
      row.indicator = t('exportProgress.pdfCreatingDetail', { current: row.current, total: row.total })
      break
    case 'MergeStart':
      row.indicator = t('exportProgress.pdfMerging')
      break
  }
}
