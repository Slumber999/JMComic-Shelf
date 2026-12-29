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

// 只保存重建任务需要的数据，不持久化漫画对象、图片或临时路径。
type Plan = Options & { uuid: string; id: number; name: string; total: number; current: number; remaining?: number[] }
type Job = { plan: Plan; book: Book; generation: number; base?: number; resolve?: (result: PdfResult) => void }
const key = 'pdf:queue:v1'
const jobs = new Map<string, Job>()
let sequence = 0
let tail = Promise.resolve()
let active = ''
let restored = false

function save() {
  try {
    localStorage.setItem(key, JSON.stringify(Array.from(jobs.values(), (job) => job.plan)))
  } catch (error) {
    console.warn('PDF 任务保存失败', error)
  }
}

function register(plan: Plan, book: Book) {
  const job: Job = { plan, book, generation: 0 }
  jobs.set(plan.uuid, job)
  useStore().exportProgresses.set(plan.uuid, {
    uuid: plan.uuid,
    comicTitle: plan.name,
    comicId: plan.id,
    exportType: 'pdf',
    state: 'Paused',
    queued: false,
    current: plan.current,
    total: plan.total,
    percentage: Math.min(99, (plan.current * 100) / Math.max(1, plan.total)),
    indicator: t('mobile.taskPaused'),
  })
  return job
}

export function restorePdfTasks() {
  if (restored) return
  restored = true
  try {
    const records: Plan[] = JSON.parse(localStorage.getItem(key) || '[]')
    if (!Array.isArray(records)) return
    for (const plan of records) {
      if (
        !plan ||
        typeof plan.uuid !== 'string' ||
        !/^pdf-\d+-\d+$/.test(plan.uuid) ||
        jobs.has(plan.uuid) ||
        typeof plan.name !== 'string' ||
        !Number.isSafeInteger(plan.id) ||
        plan.id <= 0 ||
        !Number.isSafeInteger(plan.total) ||
        !Number.isSafeInteger(plan.current) ||
        plan.current < 0 ||
        plan.total < plan.current ||
        (plan.source !== undefined && !['DownloadDir', 'ExportDir'].includes(plan.source)) ||
        [plan.ids, plan.remaining].some(
          (ids) => ids !== undefined && (!Array.isArray(ids) || !ids.every(Number.isSafeInteger)),
        )
      )
        continue
      register(plan, { id: plan.id, name: plan.name })
    }
  } catch (error) {
    console.warn('PDF 任务读取失败', error)
  }
}

export function enqueuePdf(book: Book, options: Options = {}): Promise<PdfResult> {
  restorePdfTasks()
  const uuid = 'pdf-' + Date.now() + '-' + ++sequence
  const job = register(
    {
      uuid,
      id: book.id,
      name: book.name,
      source: options.source,
      split: options.split,
      ids: options.ids?.slice(),
      current: 0,
      total: options.ids?.length || ('chapterInfos' in book ? book.chapterInfos.length : 0),
    },
    book,
  )
  save()
  return new Promise((resolve) => {
    job.resolve = resolve
    resumePdf(uuid)
  })
}

function failure(message: string, code = 'pdf_export'): PdfResult {
  return { status: 'error', error: { code, err_title: t('exportProgress.pdfCreateFailed'), message } }
}

async function run(job: Job, generation: number): Promise<PdfResult> {
  const { plan, book } = job
  const { uuid, source, split } = plan
  const ids = plan.remaining ?? plan.ids
  if (plan.remaining?.length === 0) return { status: 'ok', data: [] }
  if (source) return commands.exportComicPdf(book.id, source, ids ?? [], !!split, uuid)
  let comic = 'chapterInfos' in book ? book : undefined
  if (!comic) {
    const local = await commands.getLocalComic(book.id, 'DownloadDir')
    if (local && (!ids || ids.every((id) => local.chapterInfos.some((c) => c.chapterId === id)))) comic = local
    if (generation !== job.generation) return failure(t('mobile.taskPaused'))
    if (!comic) {
      const result = await commands.getComic(book.id)
      if (result.status === 'error') return result
      comic = result.data
    }
  }
  if (generation !== job.generation) return failure(t('mobile.taskPaused'))
  plan.name = comic.name
  const exported = ids ? await commands.exportPdfChapters(comic, ids, uuid) : await commands.exportPdf(comic, uuid)
  return exported.status === 'error' ? exported : { status: 'ok', data: [] }
}

export function resumePdf(uuid: string) {
  const row = useStore().exportProgresses.get(uuid)
  const job = jobs.get(uuid)
  if (!job || !row || row.state === 'Processing') return
  const generation = ++job.generation
  row.state = 'Processing'
  row.queued = true
  row.current = job.plan.current
  row.percentage = Math.min(99, (row.current * 100) / Math.max(row.total, 1))
  row.indicator = t('mobile.taskQueued')
  tail = tail
    .then(async () => {
      if (job.generation !== generation) return
      job.base = job.plan.current
      row.queued = false
      row.indicator = t('exportProgress.pdfCreating')
      active = uuid
      let result: PdfResult
      try {
        result = await run(job, generation)
      } catch (error) {
        result = failure(String(error))
      } finally {
        active = ''
      }
      if (!jobs.has(uuid) || (job.generation !== generation && result.status === 'error')) return
      if (result.status === 'ok') {
        ++job.generation
        row.state = 'End'
        row.queued = false
        row.current = row.total
        row.percentage = 100
        row.indicator = t('exportProgress.pdfCreateCompleted')
        jobs.delete(uuid)
      } else {
        row.state = 'Error'
        row.indicator = result.error.message || t('exportProgress.pdfCreateFailed')
      }
      save()
      job.resolve?.(result)
      job.resolve = undefined
    })
    .catch(console.error)
}

export function pausePdf(uuid: string) {
  const row = useStore().exportProgresses.get(uuid)
  const job = jobs.get(uuid)
  if (!job || !row || row.state !== 'Processing') return
  ++job.generation
  row.queued = false
  row.state = 'Paused'
  row.indicator = t('mobile.taskPaused')
  // 命令可能仍在等待原生线程启动，避免暂停信号早于任务注册。
  if (active === uuid) {
    const generation = job.generation
    const interrupt = async () => {
      if (active !== uuid || generation !== job.generation) return
      if (!(await commands.interruptPdf(uuid))) setTimeout(() => void interrupt().catch(console.error), 100)
    }
    void interrupt().catch(console.error)
  }
  save()
}

export function deletePdf(uuid: string) {
  pausePdf(uuid)
  jobs.get(uuid)?.resolve?.(failure(t('progressList.deleteTask'), 'pdf_cancelled'))
  jobs.delete(uuid)
  useStore().exportProgresses.delete(uuid)
  save()
}

export function updatePdf(rows: Map<string, ExportProgressData>, event: ExportPdfEvent) {
  const row = rows.get(event.data.uuid)
  if (!row || row.exportType !== 'pdf') return
  if (event.event === 'CreateEnd' || event.event === 'MergeEnd') {
    row.chapterExportDir = event.data.chapterExportDir
    return
  }
  const job = jobs.get(row.uuid)
  const plan = job?.plan
  if (event.event === 'SplitPlan' && plan) {
    plan.remaining = event.data.chapterIds.slice()
    save()
    return
  }
  if (row.state !== 'Processing' && !(row.state === 'Paused' && event.event === 'CreateProgress')) return
  switch (event.event) {
    case 'CreateStart':
      row.total = event.data.total + (plan?.current ?? 0)
      if (plan) plan.total = row.total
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
      if (plan?.remaining) {
        const count = Math.min(plan.remaining.length, (job?.base ?? 0) + event.data.current - plan.current)
        if (count > 0) {
          plan.remaining.splice(0, count)
          plan.current += count
          save()
        }
      }
      row.current = Math.max(row.current, plan?.current || event.data.current)
      row.percentage = Math.max(row.percentage, Math.min(99, (row.current * 100) / Math.max(1, row.total)))
      if (row.state === 'Paused') return
      row.indicator = t('exportProgress.pdfCreatingDetail', { current: row.current, total: row.total })
      break
    case 'MergeStart':
      row.indicator = t('exportProgress.pdfMerging')
      break
  }
}
