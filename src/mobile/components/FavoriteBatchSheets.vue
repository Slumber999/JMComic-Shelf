<script setup lang="ts">
import { computed, ref } from 'vue'
import { useMessage } from 'naive-ui'
import { commands, type Comic, type DownloadFormat } from '../../bindings.ts'
import { enqueuePdf } from '../../pdfTasks.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { retryResult } from '../netRetry.ts'
import FormatChooseSheet from './FormatChooseSheet.vue'
import BatchChapterSheet from './BatchChapterSheet.vue'
import ChapterChooseSheet, { type ChapterOption } from './ChapterChooseSheet.vue'

const props = defineProps<{
  orderedIds: () => number[]
  favoriteRequest: () => () => boolean
  hasSelection: boolean
  disabled: boolean
}>()
const emit = defineEmits<{ done: [] }>()
const { t } = useI18n()
const store = useStore()
const message = useMessage()
const busyAction = ref<'download' | 'exportCbz' | ''>('')
const batchDone = ref(0)
const batchTotal = ref(0)

/// 下载 / 导出共用通用格式弹层：选定格式后才开始批量操作
const downloadSheetShowing = ref(false)
const exportSheetShowing = ref(false)

/// 批量操作的目标：每本带一份「这次处理哪些章节」，多章漫画先让用户决定
interface BatchPlan {
  comic: Comic
  ids: number[]
  skip: boolean
}
const pendingPlans = ref<BatchPlan[]>([])
/// 多章漫画的决策弹层：跳过 / 逐本选章节 / 全部
const batchSheetShowing = ref(false)
const batchSheetMode = ref<'download' | 'export'>('download')
const multiChapterNames = ref<string[]>([])
/// 「选择章节」时逐本弹章节面板
const pickShowing = ref(false)
const pickQueue = ref<number[]>([])
const pickIndex = ref(0)
const pickComic = ref<Comic>()
const pickDefaultIds = ref<number[]>([])
/// 逐本选择时的「第 x / y 本」
const pickTotal = ref(0)
const pickCurrent = ref(0)
/// 取详情期间先挡住重复点击（批量前要先知道每本有几章）
const preparing = ref(false)
/// 详情缓存：同一本再操作一次不用重新请求
const detailCache = new Map<number, Comic>()
const downloadFormat = ref<DownloadFormat>('Jpeg')
/// 导出格式只记住这次的选择，用来给面板高亮默认项
const exportFormat = ref<'pdf' | 'cbz'>('pdf')

/// 下载格式选项：顺序按枚举书写顺序，文案与详情页共用
const DOWNLOAD_FORMATS: Record<DownloadFormat, { label: string; hintKey: string }> = {
  Jpeg: { label: 'jpg', hintKey: 'mobile.downloadJpegHint' },
  Png: { label: 'png', hintKey: 'mobile.downloadPngHint' },
  Webp: { label: 'webp', hintKey: 'mobile.downloadWebpHint' },
}
const DOWNLOAD_FORMAT_ORDER = Object.keys(DOWNLOAD_FORMATS) as DownloadFormat[]
const downloadFormatOptions = computed(() =>
  DOWNLOAD_FORMAT_ORDER.map((format) => ({
    value: format,
    label: DOWNLOAD_FORMATS[format].label,
    hint: t(DOWNLOAD_FORMATS[format].hintKey),
  })),
)
const exportFormatOptions = computed(() => [
  { value: 'pdf', label: 'PDF' },
  { value: 'cbz', label: 'CBZ', hint: t('mobile.exportCbzHint') },
])

function isDownloadFormat(value: string | null): value is DownloadFormat {
  return value !== null && DOWNLOAD_FORMAT_ORDER.some((format) => format === value)
}

/// 上次选的下载格式与详情页共用同一个键：只决定面板打开时高亮哪一项
const DOWNLOAD_FORMAT_KEY = 'mobile:downloadFormat'

function rememberedDownloadFormat(): DownloadFormat {
  try {
    const saved = localStorage.getItem(DOWNLOAD_FORMAT_KEY)
    if (isDownloadFormat(saved)) {
      return saved
    }
  } catch {
    // 忽略 localStorage 读取失败
  }
  return store.config?.downloadFormat ?? 'Jpeg'
}

function rememberDownloadFormat(format: DownloadFormat) {
  try {
    localStorage.setItem(DOWNLOAD_FORMAT_KEY, format)
  } catch {
    // 忽略 localStorage 写入失败
  }
}

const busy = computed(() => props.disabled || busyAction.value !== '' || preparing.value)
const busyText = computed(() => {
  if (preparing.value) return t('mobile.batchPreparing')
  if (!busyAction.value) return ''
  return t('mobile.batchProgress', {
    action: t(busyAction.value === 'download' ? 'mobile.batchDownloading' : 'mobile.batchExporting'),
    done: batchDone.value,
    total: batchTotal.value,
  })
})

function reset() {
  downloadSheetShowing.value = exportSheetShowing.value = false
  batchSheetShowing.value = pickShowing.value = false
  pendingPlans.value = []
  pickComic.value = undefined
  pickQueue.value = []
  detailCache.clear()
}

/// 并行取选中漫画的详情并缓存
async function loadSelectedComics(): Promise<Comic[]> {
  const current = props.favoriteRequest()
  const ids = props.orderedIds()
  preparing.value = true
  batchDone.value = 0
  batchTotal.value = ids.length
  try {
    const results = await Promise.all(
      ids.map(async (id) => {
        const cached = detailCache.get(id)
        if (cached !== undefined) {
          return cached
        }
        try {
          const result = await retryResult(() => commands.getComic(id))
          if (result.status === 'error') {
            console.error(result.error)
            return undefined
          }
          if (!current()) return undefined
          detailCache.set(id, result.data)
          return result.data
        } catch (error) {
          console.error(error)
          return undefined
        } finally {
          batchDone.value += 1
        }
      }),
    )
    return results.filter((comic): comic is Comic => comic !== undefined)
  } finally {
    preparing.value = false
  }
}

/// 批量入口：多章漫画先问怎么处理
async function startBatch(mode: 'download' | 'export') {
  if (!props.hasSelection || busy.value) {
    return
  }
  batchSheetMode.value = mode
  const current = props.favoriteRequest()
  const comics = await loadSelectedComics()
  if (!current()) return
  if (comics.length === 0) {
    message.warning(t('mobile.startFailed'))
    return
  }
  pendingPlans.value = comics.map((comic) => ({
    comic,
    ids:
      mode === 'download'
        ? comic.chapterInfos.filter((chapter) => chapter.isDownloaded !== true).map((chapter) => chapter.chapterId)
        : comic.chapterInfos.map((chapter) => chapter.chapterId),
    skip: false,
  }))

  const multi = pendingPlans.value.filter((plan) => plan.comic.chapterInfos.length > 1)
  if (multi.length === 0) {
    openFormatSheet()
    return
  }
  multiChapterNames.value = multi.map((plan) => plan.comic.name)
  batchSheetShowing.value = true
}

/// 多章漫画的处理方式
function onBatchChoice(choice: 'skip' | 'pick' | 'all') {
  batchSheetShowing.value = false
  if (choice === 'skip') {
    for (const plan of pendingPlans.value) {
      if (plan.comic.chapterInfos.length > 1) {
        plan.skip = true
      }
    }
    openFormatSheet()
    return
  }
  if (choice === 'all') {
    openFormatSheet()
    return
  }

  pickQueue.value = pendingPlans.value
    .map((plan, index) => (plan.comic.chapterInfos.length > 1 ? index : -1))
    .filter((index) => index >= 0)
  pickTotal.value = pickQueue.value.length
  nextPick()
}

function nextPick() {
  const index = pickQueue.value.shift()
  if (index === undefined) {
    openFormatSheet()
    return
  }
  const plan = pendingPlans.value[index]
  pickIndex.value = index
  pickCurrent.value = pickTotal.value - pickQueue.value.length
  pickComic.value = plan.comic
  pickDefaultIds.value = plan.ids
  pickShowing.value = true
}

const pickStepText = computed(() =>
  pickTotal.value > 1
    ? t('mobile.chapterChooseStep', { current: pickCurrent.value, total: pickTotal.value })
    : undefined,
)

const pickChapters = computed<ChapterOption[]>(() =>
  (pickComic.value?.chapterInfos ?? []).map((chapter) => ({
    id: chapter.chapterId,
    title: chapter.chapterTitle,
    downloaded: chapter.isDownloaded === true,
  })),
)

function onChapterPick(ids: number[]) {
  const plan = pendingPlans.value[pickIndex.value]
  if (plan !== undefined) {
    plan.ids = ids
  }
  pickShowing.value = false
  nextPick()
}

/// 章节范围定下来后弹格式面板
function openFormatSheet() {
  if (batchSheetMode.value === 'download') {
    downloadFormat.value = rememberedDownloadFormat()
    downloadSheetShowing.value = true
    return
  }
  exportSheetShowing.value = true
}

/// 选定格式后逐本建下载任务
async function downloadWithFormat(value: string) {
  if (!isDownloadFormat(value) || !props.hasSelection || busy.value) {
    return
  }
  const format = value
  busyAction.value = 'download'
  batchDone.value = 0
  batchTotal.value = pendingPlans.value.length
  let created = 0
  let alreadyDownloaded = 0
  let failed = 0
  try {
    // 只改内存，写盘交给统一保存
    if (store.config !== undefined) {
      store.config.downloadFormat = format
    }
    rememberDownloadFormat(format)
    downloadSheetShowing.value = false
    // 按列表顺序逐本建任务
    for (const plan of pendingPlans.value) {
      if (plan.skip) {
        batchDone.value += 1
        continue
      }
      if (plan.ids.length === 0) {
        alreadyDownloaded += 1
        batchDone.value += 1
        continue
      }
      try {
        // 只建选中章节的任务
        await commands.createDownloadTasks(plan.comic, plan.ids)
        created += 1
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
  }

  const parts = [t('favorite.createdTasks', { created })]
  if (alreadyDownloaded > 0) {
    parts.push(t('favorite.allDownloaded', { count: alreadyDownloaded }))
  }
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
  }
  if (failed > 0) {
    message.warning(parts.join('，'), { duration: 8000 })
  } else {
    message.success(parts.join('，'), { duration: 8000 })
  }
  emit('done')
}

/// 选定格式后关面板，再按格式走各自的批量导出
async function exportWithFormat(value: string) {
  if (busy.value || (value !== 'pdf' && value !== 'cbz')) {
    return
  }
  exportFormat.value = value
  exportSheetShowing.value = false
  if (value === 'pdf') {
    await exportSelectedPdf()
  } else {
    await exportSelectedCbz()
  }
}

/// 逐本导出 cbz：免下载直出，每本一个导出任务，失败只影响这一本
async function exportSelectedCbz() {
  if (!props.hasSelection || busy.value) {
    return
  }
  const plans = pendingPlans.value.filter((plan) => !plan.skip && plan.ids.length > 0)
  busyAction.value = 'exportCbz'
  batchDone.value = 0
  batchTotal.value = plans.length
  let exported = 0
  let failed = 0
  try {
    for (const plan of plans) {
      try {
        // 按选中的章节导（全部时就是所有章节）
        const result = await commands.exportCbzChaptersWithoutDownload(plan.comic, plan.ids)
        if (result.status === 'error') {
          failed += 1
          console.error(result.error)
        } else {
          exported += 1
        }
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
  }

  const parts: string[] = []
  if (exported > 0) {
    parts.push(t('favorite.exportedMsg', { count: exported }))
  }
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
  }
  if (parts.length === 0) {
    parts.push(t('mobile.batchFailed', { count: plans.length }))
  }
  const summary = parts.join('，')
  if (failed > 0) {
    message.warning(summary, { duration: 8000 })
  } else {
    message.success(summary, { duration: 8000 })
  }
  if (exported > 0) {
    emit('done')
  }
}

async function exportSelectedPdf() {
  const plans = pendingPlans.value.filter((plan) => !plan.skip && plan.ids.length > 0)
  if (plans.length === 0 || busy.value) {
    return
  }
  const jobs = plans.map(({ comic, ids }) => enqueuePdf(comic, { ids }))
  message.info(t('exportProgress.pdfQueued'))
  emit('done')
  const results = await Promise.all(jobs)
  const failed = results.filter(result => result.status === 'error' && result.error.code !== 'pdf_cancelled').length
  const completed = results.filter(result => result.status === 'ok').length
  if (failed) message.warning(t('mobile.pdfFailed', { count: failed }))
  else if (completed) message.success(t('mobile.pdfExported', { count: completed }))
}

defineExpose({ startBatch, reset, busy, busyText })
</script>

<template>
  <!-- 选中项里有多章漫画：先决定跳过 / 逐本选章节 / 全部章节 -->
  <batch-chapter-sheet
    v-model:showing="batchSheetShowing"
    :mode="batchSheetMode"
    :names="multiChapterNames"
    @choose="onBatchChoice" />

  <!-- 逐本选章节：和详情页共用同一张章节面板 -->
  <chapter-choose-sheet
    v-if="pickComic !== undefined"
    v-model:showing="pickShowing"
    :mode="batchSheetMode"
    :chapters="pickChapters"
    :default-selected="pickDefaultIds"
    :comic-name="pickComic.name"
    :step-text="pickStepText"
    @confirm="onChapterPick" />

  <!-- 下载 / 导出格式面板：选定后才开始批量操作，取消则什么都不做 -->
  <format-choose-sheet
    v-model:showing="downloadSheetShowing"
    :title="t('mobile.downloadChooseTitle')"
    :options="downloadFormatOptions"
    :selected="downloadFormat"
    :busy="busy"
    @confirm="downloadWithFormat" />

  <format-choose-sheet
    v-model:showing="exportSheetShowing"
    :title="t('mobile.exportChooseTitle')"
    :options="exportFormatOptions"
    :selected="exportFormat"
    :busy="busy"
    @confirm="exportWithFormat" />
</template>
