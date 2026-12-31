<script setup lang="ts">
import { captureAnchor } from '../reader/scrollAnchor.ts'
import { pageAtOffset } from '../reader/pageAtOffset.ts'
import PdfFailure from '../reader/PdfFailure.vue'
import type { ReaderChapter as PdfChapter } from '../bindings.ts'
import { usePageCanvas } from './reader/usePageCanvas.ts'
import { useChapterLoader } from '../reader/useChapterLoader.ts'
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { commands } from '../bindings.ts'
import type { Comic, ReaderComic } from '../bindings.ts'
import ReaderSheets from './components/ReaderSheets.vue'
import { useMessage } from 'naive-ui'
import { useI18n } from '../i18n.ts'
import { usePageSaving } from './reader/usePageSaving.ts'
import { getProgress, getReadChapters, markChapterRead, saveProgress as saveReaderProgress } from '../reader/progress.ts'
import { recordLocalHistory } from '../reader/history.ts'
import { readerPageUrl } from '../reader/protocol.ts'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import type { CommentTarget } from '../comments/useComments.ts'
import MobileCommentSheet from './components/MobileCommentSheet.vue'
import ReaderProgressBar from './components/ReaderProgressBar.vue'
import { splitAuthorNames } from '../authorNames.ts'
import ReaderRail from './components/ReaderRail.vue'
import { findExportedComic, resolveLocalComic } from '../reader/localReader.ts'
import { readerLoadingGif, warmReaderLoadingGif } from './readerLoadingGif.ts'
import { readerHand } from './useReaderHand.ts'
import { readerVolumeKeys } from './useReaderVolume.ts'
import { useReaderGestures, type ReadingMode } from './reader/useReaderGestures.ts'
import { useOverlayLayer } from './useNavStack.ts'

/// 手机专用阅读器：操作栏竖排在左右一侧、底部是可拖动进度条；swipe 翻页、单击切换控件
const props = defineProps<{ comic?: Comic; comicId?: number; startChapter?: number }>()
const showing = defineModel<boolean>('showing', { required: true })

const { t } = useI18n()
const message = useMessage()

const readerComic = ref<ReaderComic>()
const chapterIndex = ref<number>(0)
const pageIndex = ref<number>(0)
/// 默认条漫上下滑动
const readingMode = ref<ReadingMode>('scroll')
const opening = ref<boolean>(false)
const isFavorite = ref<boolean>(false)
const commentDrawerShowing = ref<boolean>(false)
const chapterSheetShowing = ref<boolean>(false)

const scrollContainer = ref<HTMLElement>()
/// 在线打开 / 章节加载偶发失败（线路抖动）：自动重试一次再报错
const OPEN_RETRY_DELAY_MS = 400
const CHAPTER_RETRY_DELAY_MS = 350
const { preparing, chapterFailed, blockNums, cancelChapter, loadChapter } = useChapterLoader(
  (error) => console.error(error),
  CHAPTER_RETRY_DELAY_MS,
)
/// 还没量到图片真实比例时的占位高度（宽:高 = 3:4）
const PLACEHOLDER_RATIO = 4 / 3
/// 每页图片的真实高宽比（token:index -> ratio）：知道比例后页面高度固定，
const pageRatios = reactive(new Map<string, number>())
/// 滚动区宽度（像素）：按它算每页占位高度（缩放时一起翻倍）
const viewportWidth = ref(0)
/// 浮动控件（竖排操作栏 + 底部工具组）的显隐
const barVisible = ref<boolean>(true)
let closed = true
let scrollRaf = 0
let resizeObserver: ResizeObserver | undefined
let gifObserver: IntersectionObserver | undefined
const seeking = ref<boolean>(false)
const seekRatio = ref<number>()
/// 拖动期间只挂当前页，手指停住 150ms（或松手）后才恢复邻页与预取
const seekSettled = ref<boolean>(true)
let seekSettleTimer = 0

function clearSeekSettleTimer(): void {
  if (seekSettleTimer !== 0) {
    window.clearTimeout(seekSettleTimer)
    seekSettleTimer = 0
  }
}

function scheduleSeekSettle(): void {
  clearSeekSettleTimer()
  seekSettled.value = false
  seekSettleTimer = window.setTimeout(() => {
    seekSettleTimer = 0
    seekSettled.value = true
  }, 150)
}
/// 当前视口附近（IO 提前 1.8 屏）需要显示禁漫娘动画的页
const gifPages = ref<Record<number, boolean>>({})

/// 章节目录面板也单独占一层历史：返回只关目录
useOverlayLayer(chapterSheetShowing)

const pageUrl = readerPageUrl

const chapters = computed(() => readerComic.value?.chapters ?? [])
const currentChapter = computed(() => chapters.value[chapterIndex.value])
const pageCount = computed(() => (chapterFailed.value ? 0 : currentChapter.value?.pageCount ?? 0))
/// 打开 + 准备章节都算加载中：这段里 pageCount 还是 0，不能当成"没有图片"
const loadingChapter = computed(() => opening.value || preparing.value)
const comicId = computed(() => props.comic?.id ?? props.comicId ?? 0)
const comicTitle = computed(() => props.comic?.name ?? readerComic.value?.title ?? '')
const comicAuthors = computed(() =>
  splitAuthorNames(props.comic?.author?.length ? props.comic.author : readerComic.value?.author ?? []).join(' / '),
)
const commentTarget = computed<CommentTarget | undefined>(() =>
  comicId.value === 0 ? undefined : { kind: 'comic', id: comicId.value },
)
/// 评论抽屉的章节表：跟着阅读器章节顺序，默认看当前这一话的评论
const commentChapters = computed(() => chapters.value.map((chapter) => ({ title: chapter.title })))

const pageUrls = computed<string[]>(() => {
  const chapter = currentChapter.value
  if (chapter === undefined) {
    return []
  }
  return Array.from({ length: chapter.pageCount }, (_, index) => pageUrl(chapter.token, index))
})

/// 每页的加载状态：没有记录就是加载中
const pageStates = ref<Record<number, 'ok' | 'failed'>>({})
const currentPageState = computed(() => pageStates.value[pageIndex.value])
/// 单页加载失败（多数是自定义协议 8s 超时先回了 504）：带 ?r=n 延迟重试两次。
/// 后台取图/取封面成功后已经写进缓存，重试基本一次就能命中；别无限重试坏图
const PAGE_RETRY_DELAY_MS = 1200
const MAX_PAGE_RETRIES = 2
const pageRetries = ref<Record<number, number>>({})

function pageSrc(index: number, url: string): string {
  const retry = pageRetries.value[index] ?? 0
  return retry === 0 ? url : url + '?r=' + retry
}

function onPageError(index: number): void {
  setPageState(index, 'failed')
  const retries = pageRetries.value
  const used = pageRetries.value[index] ?? 0
  if (used >= MAX_PAGE_RETRIES) {
    return
  }
  window.setTimeout(() => {
    if (closed || retries !== pageRetries.value || pageStates.value[index] !== 'failed') return
    retries[index] = used + 1
  }, PAGE_RETRY_DELAY_MS)
}

// ---------- 占位与禁漫娘动画 ----------

/// 禁漫娘动画只给视口附近的页（IO 提前 1.8 屏挂上），当前页始终有：
function showGif(index: number): boolean {
  if (readingMode.value === 'paged') {
    return index === pageIndex.value
  }
  return index === pageIndex.value || gifPages.value[index] === true
}

const gifStyle = { backgroundImage: 'url("' + readerLoadingGif + '")' }

function syncGifObserver() {
  gifObserver?.disconnect()
  gifObserver = undefined
  const container = scrollContainer.value
  if (container === undefined || readingMode.value !== 'scroll') {
    return
  }

  gifObserver = new IntersectionObserver(
    (entries) => {
      const next = { ...gifPages.value }
      for (const entry of entries) {
        const index = Number((entry.target as HTMLElement).dataset.pageIndex)
        if (Number.isNaN(index)) {
          continue
        }
        if (entry.isIntersecting) {
          next[index] = true
        } else {
          delete next[index]
        }
      }
      gifPages.value = next
    },
    { root: container, rootMargin: '180% 0px', threshold: 0 },
  )

  for (const element of container.querySelectorAll<HTMLElement>('[data-page-index]')) {
    gifObserver.observe(element)
  }
}

function ratioKey(index: number): string {
  return String(currentChapter.value?.token ?? 0) + ':' + index
}

function pageHeight(index: number): number {
  const ratio = pageRatios.get(ratioKey(index)) ?? currentChapter.value?.ratios?.[index] ?? PLACEHOLDER_RATIO
  const width = viewportWidth.value || 360
  return Math.round(width * ratio)
}

/// 记录图片比例并保持滚动位置
function onScrollPageLoad(index: number, event: Event) {
  const image = event.currentTarget as HTMLImageElement | null
  if (image !== null && image.naturalWidth > 0) {
    if (!drawScrambledPage(index, image)) {
      setPageState(index, 'failed')
      return
    }
    const ratio = image.naturalHeight / image.naturalWidth
    const key = ratioKey(index)
    const before = pageRatios.get(key) ?? currentChapter.value?.ratios?.[index] ?? PLACEHOLDER_RATIO
    if (Number.isFinite(ratio) && ratio > 0 && Math.abs(ratio - before) > 0.001) {
      const restore = captureAnchor(scrollContainer.value, scrollLayer.value, scrollScale.value, scrollTy.value)
      pageRatios.set(key, ratio)
      if (restore) void nextTick(restore)
    }
  }
  setPageState(index, 'ok')
}

// ---------- 控件显隐 ----------

/// 显隐只由「点正文空白区」的 toggleBar 控制：不自动淡出，翻页 / 切章 / 滚动也不改它
/// 刚唤出的这一下点击不能再落到按钮上：记录唤出时间，吞掉紧随其后的 click
let barRevealAt = 0

function showBar() {
  if (!barVisible.value) {
    barRevealAt = performance.now()
  }
  barVisible.value = true
}

function suppressAfterReveal(event: MouseEvent) {
  if (barRevealAt !== 0 && performance.now() - barRevealAt < 500) {
    barRevealAt = 0
    event.preventDefault()
    event.stopPropagation()
  }
}

function hideBar() {
  barVisible.value = false
}

function toggleBar() {
  if (barVisible.value) {
    hideBar()
  } else {
    showBar()
  }
}

// ---------- 打开 / 关闭与进度 ----------

watch(
  showing,
  async (value) => {
    if (value) {
      await open()
    } else {
      await close()
    }
  },
  { immediate: true },
)

/// 本地优先：下载/导出卡片带来的 Comic 直接用，详情页只给 ID 时先看导出目录里的 cbz
/// （和桌面详情页共用 resolveLocalComic）；本地文件读不出来才回落在在线阅读。
async function openReaderLocalFirst(): Promise<ReaderComic | undefined> {
  const local =
    props.comic !== undefined ? await resolveLocalComic(props.comic) : await findExportedComic(comicId.value)
  if (local !== undefined) {
    const localResult = await commands.openComicReader(local)
    if (localResult.status === 'ok') {
      return localResult.data
    }
    // 本地没有可读目录时按 ID 重新查找，不弹下载专用文案
    console.error(localResult.error)
  }

  let onlineResult = await commands.openReaderById(comicId.value)
  if (onlineResult.status === 'error') {
    // 章节加载失败自动重试一次
    await new Promise((resolve) => window.setTimeout(resolve, OPEN_RETRY_DELAY_MS))
    if (closed) {
      return undefined
    }
    onlineResult = await commands.openReaderById(comicId.value)
  }

  // 后端 open_reader_by_id 也是本地优先（下载目录 → 导出目录），成功就直接用
  if (onlineResult.status === 'ok') {
    return onlineResult.data
  }

  console.error(onlineResult.error)
  // 在线失败不该复用「请先确认已经下载完成」那句下载文案：按本地/在线分开提示
  const triedLocal = local !== undefined
  message.error(t(triedLocal ? 'mobile.readerOpenLocalFailed' : 'mobile.readerOpenOnlineFailed'), {
    duration: 6000,
  })
  return undefined
}

async function open() {
  opening.value = true
  closed = false
  readingMode.value = 'scroll'
  pageStates.value = {}
  pageRetries.value = {}
  pageRatios.clear()
  pageIndex.value = 0
  chapterIndex.value = 0
  seekRatio.value = undefined
  seeking.value = false
  seekSettled.value = true
  clearSeekSettleTimer()
  barVisible.value = true
  warmReaderLoadingGif()

  const comic = await openReaderLocalFirst()
  if (closed) {
    return
  }
  if (comic === undefined) {
    opening.value = false
    showing.value = false
    return
  }

  readerComic.value = comic
  applyStartChapter()

  // 先用传入的值垫底，再从服务端刷新一次收藏状态
  isFavorite.value = props.comic?.is_favorite ?? false
  if (!comic.chapters.some((chapter) => chapter.pdf || chapter.cbz)) void commands.getComic(comicId.value).then((comicResult) => {
    if (comicResult.status === 'ok') {
      isFavorite.value = comicResult.data.is_favorite
    }
  })

  opening.value = false
  if (!(await loadChapter(currentChapter.value)) || closed) return
  saveProgress()

  await nextTick()
  measureViewport()
  syncGifObserver()
  scrollToCurrentPage()
  markCurrentChapterRead()
}

function applyStartChapter() {
  const count = chapters.value.length
  if (count === 0) {
    chapterIndex.value = 0
    return
  }

  const start = props.startChapter
  if (start !== undefined && Number.isFinite(start)) {
    chapterIndex.value = Math.min(Math.max(Math.trunc(start), 0), count - 1)
    return
  }

  if (count > 1) {
    const progress = getProgress(comicId.value)
    if (progress !== undefined) {
      chapterIndex.value = Math.min(Math.max(progress.chapter, 0), count - 1)
    }
  }
}

async function close() {
  if (closed) {
    return
  }
  closed = true
  cancelChapter()
  gifObserver?.disconnect()
  gifObserver = undefined
  readerComic.value = undefined
  chapterIndex.value = 0
  pageIndex.value = 0
  pageStates.value = {}
  pageRatios.clear()
  seekRatio.value = undefined
  seeking.value = false
  seekSettled.value = true
  clearSeekSettleTimer()
  
  await commands.closeReader()
}

function saveProgress() {
  saveReaderProgress(comicId.value, {
    chapter: chapterIndex.value,
    chapterTitle: currentChapter.value?.title ?? '',
    comicTitle: comicTitle.value,
    totalChapters: chapters.value.length,
  })
}

/// 记已读：只在章节就绪、第一页渲染之后调用；请求失败的章节不算读过
function markCurrentChapterRead() {
  if (pageCount.value === 0) {
    return
  }
  markChapterRead(comicId.value, chapterIndex.value)
  recordLocalHistory({
    comicId: comicId.value,
    comicTitle: comicTitle.value,
    chapter: chapterIndex.value,
    chapterTitle: currentChapter.value?.title ?? '',
    totalChapters: chapters.value.length,
  })
}

// ---------- 翻页 / 滚动 ----------

function goToPage(index: number) {
  const count = pageCount.value
  if (count === 0) {
    return
  }
  const next = Math.min(Math.max(index, 0), count - 1)
  if (next === pageIndex.value) {
    return
  }
  pageIndex.value = next
  void nextTick(scrollToCurrentPage)
}

function readOnline(chapter: PdfChapter, token: number) {
  if (closed || currentChapter.value !== chapter || (!chapter.pdf && !chapter.cbz)) return
  Object.assign(chapter, { token, online: true, pdf: false, cbz: false, ratios: [], pageCount: 0 })
  void goToChapter(chapterIndex.value)
}

async function goToChapter(index: number, page = 0) {
  const count = chapters.value.length
  if (count === 0) {
    return
  }

  chapterIndex.value = Math.min(Math.max(index, 0), count - 1)
  pageIndex.value = 0
  pageStates.value = {}
  pageRetries.value = {}
  if (!(await loadChapter(currentChapter.value)) || closed) return
  pageIndex.value = Math.min(Math.max(page, 0), Math.max(pageCount.value - 1, 0))
  saveProgress()
  await nextTick()
  syncGifObserver()
  scrollToCurrentPage()
  showBar()
  markCurrentChapterRead()
}

/// 章末二次确认：第一次触发只提示，第二次才真正进下一章
const nextArmed = ref(false)
const pullReady = ref(false)
let nextArmedTimer = 0
let pullStartY: number | null = null

function armNextChapter() {
  nextArmed.value = true
  window.clearTimeout(nextArmedTimer)
  nextArmedTimer = window.setTimeout(() => {
    nextArmed.value = false
  }, 2500)
}

function triggerNextChapter() {
  if (!hasNextChapter.value) {
    return
  }
  if (nextArmed.value) {
    nextArmed.value = false
    window.clearTimeout(nextArmedTimer)
    nextChapter()
    return
  }
  armNextChapter()
}

const hasNextChapter = computed(() => chapterIndex.value < chapters.value.length - 1)

function atScrollBottom(): boolean {
  const container = scrollContainer.value
  return container !== undefined && container.scrollTop + container.clientHeight >= container.scrollHeight - 8
}

function onTouchStart(event: TouchEvent) {
  if (readingMode.value !== 'scroll' || !hasNextChapter.value || !atScrollBottom() || event.touches.length !== 1) {
    pullStartY = null
    return
  }
  pullStartY = event.touches[0].clientY
}

function onTouchMove(event: TouchEvent) {
  if (pullStartY === null || event.touches.length !== 1) {
    return
  }
  pullReady.value = pullStartY - event.touches[0].clientY > 80
}

function onTouchEnd() {
  const go = pullReady.value
  pullReady.value = false
  pullStartY = null
  if (go) {
    nextChapter()
  }
}

function nextPage() {
  if (pageIndex.value < pageCount.value - 1) {
    goToPage(pageIndex.value + 1)
  } else if (chapterIndex.value < chapters.value.length - 1) {
    triggerNextChapter()
  }
}

function prevPage() {
  if (pageIndex.value > 0) {
    goToPage(pageIndex.value - 1)
  } else if (chapterIndex.value > 0) {
    void goToChapter(chapterIndex.value - 1)
  }
}

function nextChapter() {
  if (chapterIndex.value < chapters.value.length - 1) {
    void goToChapter(chapterIndex.value + 1)
  }
}

function prevChapter() {
  if (chapterIndex.value > 0) {
    void goToChapter(chapterIndex.value - 1)
  }
}

function measureViewport() {
  const container = scrollContainer.value
  if (container === undefined) {
    return
  }
  if (container.clientWidth === viewportWidth.value || !container.clientWidth) return
  const restore = captureAnchor(container, scrollLayer.value, scrollScale.value, scrollTy.value)
  viewportWidth.value = container.clientWidth
  if (restore) void nextTick(restore)
}

function scrollToCurrentPage() {
  const container = scrollContainer.value
  if (container === undefined) {
    return
  }

  if (readingMode.value === 'paged') {
    container.scrollTop = 0
    container.scrollLeft = 0
    return
  }

  const target = currentPageElement()
  if (target !== null) {
    container.scrollTop = target.offsetTop
  }
}

function currentPageElement(): HTMLElement | null {
  const container = scrollContainer.value
  if (container === undefined) {
    return null
  }
  return container.querySelector<HTMLElement>('[data-page-index="' + pageIndex.value + '"]')
}

function onScroll() {
  if (readingMode.value !== 'scroll' || scrollRaf !== 0 || seeking.value) {
    return
  }
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0
    const container = scrollContainer.value
    if (container === undefined) {
      return
    }

    // 以屏幕 40% 处为当前页，滚动时顶部页码跟着走
    const layer = scrollLayer.value
    if (!layer || seeking.value || readingMode.value !== 'scroll') return
    const marker = (container.scrollTop + container.clientHeight * 0.4 - scrollTy.value) / scrollScale.value
    const current = pageAtOffset(layer.children, marker)
    pageIndex.value = current
  })
}

function setPageState(index: number, state: 'ok' | 'failed') {
  pageStates.value[index] = state
}

function setPageStateByUrl(url: string, state: 'ok' | 'failed') {
  const index = pageUrls.value.indexOf(url)
  if (index >= 0) {
    pageStates.value[index] = state
  }
}

function onPagedImageLoad(event: Event) {
  const image = event.currentTarget as HTMLImageElement | null
  if (image !== null) {
    if (!drawScrambledPage(pageIndex.value, image)) {
      setPageStateByUrl(pageUrls.value[pageIndex.value] ?? '', 'failed')
      return
    }
  }
  setPageStateByUrl(pageUrls.value[pageIndex.value] ?? '', 'ok')
}

const readChapterSet = computed(() => getReadChapters(comicId.value))

function pickChapter(index: number) {
  chapterSheetShowing.value = false
  if (index === chapterIndex.value) {
    showBar()
    return
  }
  void goToChapter(index)
}

// ---------- 进度条：只表示当前章节的页进度（0 ~ pageCount-1），拖动不跨章 ----------

const pageProgress = computed(() => {
  const count = pageCount.value
  if (count <= 1) {
    return 0
  }
  return pageIndex.value / (count - 1)
})

const progressChapterTitle = computed(() => currentChapter.value?.title ?? comicTitle.value)

const progressPageLabel = computed(() => {
  const count = pageCount.value
  return count > 0 ? t('mobile.readerPageOf', { page: pageIndex.value + 1, total: count }) : ''
})

function pageAtRatio(ratio: number): number {
  const count = pageCount.value
  if (count <= 1) {
    return 0
  }
  return Math.min(count - 1, Math.max(0, Math.round(Math.min(1, Math.max(0, ratio)) * (count - 1))))
}

function onSeekPreview(ratio: number) {
  seeking.value = true
  seekRatio.value = ratio
  scheduleSeekSettle()
  const page = pageAtRatio(ratio)
  if (page !== pageIndex.value) {
    goToPage(page)
  }
}

function onSeek(ratio: number) {
  seeking.value = false
  seekSettled.value = true
  clearSeekSettleTimer()
  seekRatio.value = undefined
  const page = pageAtRatio(ratio)
  if (page !== pageIndex.value) {
    goToPage(page)
  }
  // 松手后恢复邻页预取（拖动期间被跳过）
  showBar()
}

const {
  pagedImage, scrollLayer, zoomStyle, zoomScale, scrollZoomStyle, scrollScale, scrollTy,
  saveSheetShowing, savePage, resetZoom, onPageContextMenu,
  onPointerDown, onPointerMove, onPointerUp, onPointerCancel,
} = useReaderGestures({
  scrollContainer, readingMode, pageCount, pageIndex, loadingChapter, prevPage, nextPage, toggleBar,
})

const canvas = usePageCanvas({ readingMode, scrollContainer, pagedImage, blockNums, pageIndex, pageCount })
const { blockNumAt, drawScrambledPage, canvasNeeded } = canvas
const { collectCurrentPage, savePageToGallery } = usePageSaving({
  currentChapter, comicId, comicTitle, pageUrls, savePage, saveSheetShowing, pageSrc, canvas,
})

// ---------- 音量键翻页（安卓原生把按键转成事件） ----------

let lastVolumeAt = 0

function onVolumeKey(direction: number) {
  if (!readerVolumeKeys.value || !showing.value || pageCount.value === 0 || loadingChapter.value) {
    return
  }
  const now = Date.now()
  if (now - lastVolumeAt < 150) {
    return
  }
  lastVolumeAt = now
  if (readingMode.value === 'paged') {
    if (direction < 0) {
      prevPage()
    } else {
      nextPage()
    }
    return
  }
  const container = scrollContainer.value
  if (direction > 0 && hasNextChapter.value && atScrollBottom()) {
    triggerNextChapter()
    return
  }
  container?.scrollBy({ top: direction * container.clientHeight * 0.9, behavior: 'smooth' })
}

// ---------- 生命周期 ----------

watch(pageUrls, () => {
  pageStates.value = {}
  resetZoom()
  void nextTick(syncGifObserver)
})

watch([chapterIndex, readingMode], () => {
  nextArmed.value = false
  pullReady.value = false
  resetZoom()
})
// 翻页模式换页要复位；条漫模式翻页是滚动带来的，复位会把放大打断
watch(pageIndex, () => {
  if (readingMode.value === 'paged') {
    resetZoom()
  }
})

watch(readingMode, () => {
  void nextTick(() => {
    scrollToCurrentPage()
    syncGifObserver()
  })
})
watch(
  scrollContainer,
  (container) => {
    resizeObserver?.disconnect()
    resizeObserver = undefined
    if (container === undefined) {
      return
    }
    measureViewport()
    resizeObserver = new ResizeObserver(measureViewport)
    resizeObserver.observe(container)
  },
  { flush: 'post' },
)

onMounted(() => {
  measureViewport()
  warmReaderLoadingGif()
  // 原生侧低内存回调的入口（见 gen/android 的 MainActivity.onTrimMemory）
  const host = window as Window & {
    __jmOnLowMemory?: () => void
    __jmVolumeKey?: (direction: number) => void
    JMGallery?: { setReaderActive?: (active: boolean) => void }
  }
  host.__jmVolumeKey = onVolumeKey
})

watch(
  [showing, readerVolumeKeys],
  ([visible, volumeEnabled]) => {
    const host = window as Window & { JMGallery?: { setReaderActive?: (active: boolean) => void } }
    host.JMGallery?.setReaderActive?.(visible && volumeEnabled)
  },
  { immediate: true },
)

onBeforeUnmount(() => {
  delete (window as Window & {
    __jmOnLowMemory?: () => void
    __jmVolumeKey?: (direction: number) => void
  }).__jmOnLowMemory
  delete (window as Window & { __jmVolumeKey?: (direction: number) => void }).__jmVolumeKey
  clearSeekSettleTimer()
  const host = window as Window & { JMGallery?: { setReaderActive?: (active: boolean) => void } }
  host.JMGallery?.setReaderActive?.(false)
  resizeObserver?.disconnect()
  resizeObserver = undefined
  gifObserver?.disconnect()
  gifObserver = undefined
  if (scrollRaf !== 0) {
    cancelAnimationFrame(scrollRaf)
    scrollRaf = 0
  }
  void close()
})
</script>

<template>
  <div v-if="showing" class="reader" @click.capture="suppressAfterReveal">
    <div
      ref="scrollContainer"
      class="reader-scroll" style="overflow-anchor: none"
      :class="[readingMode, { zoomed: zoomScale > 1 || scrollScale > 1 }]"
      @pointerdown="onPointerDown"
      @pointermove="onPointerMove"
      @pointerup="onPointerUp"
      @pointercancel="onPointerCancel"
      @touchstart.passive="onTouchStart"
      @touchmove.passive="onTouchMove"
      @touchend="onTouchEnd"
      @scroll="onScroll"
      @contextmenu.prevent="onPageContextMenu">
      <div v-if="loadingChapter" class="center-hint">
        <loading-spinner :size="14" />
        <span>{{ preparing ? t('reader.preparing') : t('reader.openingShort') }}</span>
      </div>
      <div v-else-if="pageCount === 0" class="center-hint">
        <PdfFailure v-if="(currentChapter?.pdf || currentChapter?.cbz)" :chapter="currentChapter" @online="readOnline" />
        <span v-else>{{ currentChapter?.online ? t('mobile.readerOnlineEmpty') : t('reader.noImages') }}</span>
        <button v-if="currentChapter?.online" class="retry-btn" type="button" @click="goToChapter(chapterIndex)">
          {{ t('mobile.retry') }}
        </button>
      </div>

      <!-- 左右翻页：一屏一页，放大后容器可横竖滚动 -->
      <div
        v-else-if="readingMode === 'paged'"
        class="paged-track"
        >
        <img
          ref="pagedImage"
          :key="pageUrls[pageIndex]"
          :src="pageSrc(pageIndex, pageUrls[pageIndex] ?? '')"
          class="paged-image"
          :style="blockNumAt(pageIndex) > 1 ? { ...zoomStyle, position: 'absolute', opacity: 0 } : zoomStyle"
          alt=""
          :draggable="false"
          fetchpriority="high"
          loading="lazy"
          crossorigin="anonymous"
          decoding="async"
          @load="onPagedImageLoad"
          @error="onPageError(pageIndex)" />
        <canvas
          v-if="blockNumAt(pageIndex) > 1 && canvasNeeded(pageIndex)"
          :key="'canvas-' + pageUrls[pageIndex]"
          class="paged-image paged-canvas"
          :style="zoomStyle" />
        <div v-if="currentPageState !== 'ok'" class="page-placeholder">
          <div v-if="showGif(pageIndex) && currentPageState !== 'failed'" class="page-gif" :style="gifStyle" />
          <PdfFailure v-if="currentPageState === 'failed' && (currentChapter?.pdf || currentChapter?.cbz)" :chapter="currentChapter" @online="readOnline" />
          <span v-else-if="currentPageState === 'failed'" class="page-fail">{{ t('reader.imageFailed') }}</span>
          <span class="page-no">{{ pageIndex + 1 }}</span>
        </div>
      </div>

      <!-- 上下滑动：每页先按固定占位高度（3:4）排好，图片加载后换成真实比例 -->
      <template v-else>
        <div ref="scrollLayer" class="scroll-layer" :style="scrollZoomStyle">
        <!-- 按章节 token 重建页面 -->
        <div
          v-for="(url, index) in pageUrls"
          :key="(currentChapter?.token ?? 0) + '-' + index"
          :data-page-index="index"
          class="scroll-page"
          :style="{ height: pageHeight(index) + 'px' }">
          <img
            :src="pageSrc(index, url)"
            class="scroll-image"
            alt=""
            :style="{ opacity: blockNumAt(index) > 1 ? 0 : 1 }"
            :fetchpriority="index === pageIndex ? 'high' : 'low'"
            crossorigin="anonymous"
            :draggable="false"
            loading="lazy"
            decoding="async"
            @load="onScrollPageLoad(index, $event)"
            @error="onPageError(index)" />
          <canvas
            v-if="blockNumAt(index) > 1 && canvasNeeded(index)"
            class="scroll-image scroll-canvas" />
          <div v-if="pageStates[index] !== 'ok'" class="page-placeholder">
            <div v-if="showGif(index) && pageStates[index] !== 'failed'" class="page-gif" :style="gifStyle" />
            <PdfFailure v-if="pageStates[index] === 'failed' && (currentChapter?.pdf || currentChapter?.cbz)" :chapter="currentChapter" @online="readOnline" />
          <span v-else-if="pageStates[index] === 'failed'" class="page-fail">{{ t('reader.imageFailed') }}</span>
            <span class="page-no">{{ index + 1 }}</span>
          </div>
        </div>
        <button class="scroll-tail" type="button" @click="nextChapter">
          {{ chapterIndex < chapters.length - 1 ? t('mobile.readerNextChapterEnd') : '' }}
        </button>
        </div>
      </template>
    </div>

    <div v-if="pullReady || nextArmed" class="chapter-hint">
      {{ pullReady ? t('mobile.readerReleaseNext') : t('mobile.readerNextAgain') }}
    </div>

    <header v-if="comicTitle || comicAuthors" class="reader-head" :class="{ hidden: !barVisible }" :aria-hidden="!barVisible">
      <strong>{{ comicTitle }}</strong>
      <span v-if="comicAuthors">{{ comicAuthors }}</span>
    </header>
    <reader-rail
      :hand="readerHand"
      :hidden="!barVisible"
      :prev-disabled="chapterIndex === 0"
      :next-disabled="chapterIndex >= chapters.length - 1"
      :comments-disabled="commentTarget === undefined"
      :show-progress="pageCount > 1"
      :comic-id="comicId"
      :is-favorite="isFavorite"
      :comic="comic"
      @back="showing = false"
      @prev="prevChapter"
      @catalog="chapterSheetShowing = true"
      @comments="commentDrawerShowing = true"
      @next="nextChapter">
      <reader-progress-bar
        :value="pageProgress"
        :chapter-count="0"
        :chapter-title="progressChapterTitle"
        :page-label="progressPageLabel"
        @preview="onSeekPreview"
        @seek="onSeek"
        @grabbing="seeking = $event" />
    </reader-rail>

    <ReaderSheets
      v-model:catalog="chapterSheetShowing"
      v-model:saving="saveSheetShowing"
      :chapters="chapters"
      :chapter-index="chapterIndex"
      :read-chapters="readChapterSet"
      @pick="pickChapter"
      @collect="collectCurrentPage"
      @save="savePageToGallery" />

    <MobileCommentSheet
      v-if="commentTarget !== undefined"
      v-model:showing="commentDrawerShowing"
      :target="commentTarget"
      :chapters="commentChapters"
      :chapter-index="chapterIndex" />
  </div>
</template>

<style scoped>
.reader {
  position: fixed;
  inset: 0;
  -webkit-touch-callout: none;
  z-index: 50;
  overflow: hidden;
  background: #111;
  color: #fff;
  user-select: none;
  -webkit-user-select: none;
}

.reader-head {
  position: absolute;
  inset: 0 0 auto;
  z-index: 7;
  padding: calc(9px + env(safe-area-inset-top)) calc(16px + env(safe-area-inset-right)) 9px calc(16px + env(safe-area-inset-left));
  background: rgb(20 20 20 / 92%);
  text-align: center;
  pointer-events: none;
  transition: opacity 0.2s ease, transform 0.2s ease;
}
.reader-head.hidden {
  opacity: 0;
  transform: translateY(-10px);
}
.reader-head strong, .reader-head span {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 14px;
  line-height: 20px;
}
.reader-head span {
  font-size: 12px;
  line-height: 18px;
  color: #c5c5c5;
}

/* 滚动区覆盖全屏 */
.reader-scroll {
  position: absolute;
  inset: 0;
  overflow: auto;
  background: #fff;
  overscroll-behavior: contain;
  -webkit-overflow-scrolling: touch;
  /* 关掉浏览器自带的双击缩放 */
  touch-action: manipulation;
  scrollbar-gutter: stable;
  scrollbar-width: thin;
  scrollbar-color: rgb(0 0 0 / 30%) transparent;
}

.reader-scroll::-webkit-scrollbar {
  width: 4px;
}

.reader-scroll::-webkit-scrollbar-thumb {
  border-radius: 2px;
  background: rgb(0 0 0 / 28%);
}

.reader-scroll.scroll {
  /* 条漫模式不需要浏览器缩放：两指缩放会把控制栏一起放大 */
  touch-action: pan-y;
}

/* 放大时禁用原生滚动 */
.reader-scroll.zoomed {
  touch-action: none;
}

.scroll-layer {
  width: 100%;
  transform-origin: 0 0;
  will-change: transform;
}

.reader-scroll.paged {
  display: flex;
  align-items: flex-start;
  justify-content: flex-start;
  /* 缩放仅作用于漫画 */
  touch-action: none;
  overflow: hidden;
}

.center-hint {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 14px;
  min-height: 100%;
  padding: 0 24px 12vh;
  box-sizing: border-box;
  color: #666;
  font-size: 13px;
}

.retry-btn {
  padding: 8px 18px;
  border: 1px solid #ff7a00;
  border-radius: 999px;
  background: none;
  color: #d96200;
  font-size: 13px;
}

.paged-track {
  position: relative;
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: center;
  width: 100%;
  height: 100%;
  min-height: 100%;
  box-sizing: border-box;
  /* 底部给固定栏（进度条 + 按钮排）让位 */
  padding-bottom: 124px;
}

.paged-image {
  display: block;
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
  user-select: none;
  -webkit-user-drag: none;
  transform-origin: 50% 50%;
  will-change: transform;
}

.scroll-page {
  position: relative;
  margin: 0;
  background: #f3f3f3;
}

.scroll-image {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  object-fit: contain;
  user-select: none;
  -webkit-user-drag: none;
}

/* 底部留出常驻进度条的高度；到底后再上拉 / 点击都进下一章 */
.scroll-tail {
  display: block;
  width: 100%;
  height: calc(124px + env(safe-area-inset-bottom));
  border: 0;
  background: transparent;
  color: #888;
  font-size: 13px;
}

.chapter-hint {
  position: absolute;
  left: 50%;
  bottom: calc(150px + env(safe-area-inset-bottom));
  z-index: 60;
  padding: 8px 18px;
  border-radius: 999px;
  background: rgb(0 0 0 / 72%);
  color: #fff;
  font-size: 13px;
  transform: translateX(-50%);
  pointer-events: none;
}

.page-placeholder {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  color: #9a9a9a;
  font-size: 12px;
  pointer-events: none;
}

/* 禁漫娘：一整块 CSS background，GIF 只解码一次；没加载出来也不影响纯色占位与页码 */
.page-gif {
  position: absolute;
  inset: 10% 14%;
  background-position: center;
  background-repeat: no-repeat;
  background-size: contain;
}

.page-fail {
  position: absolute;
  top: 50%;
  left: 50%;
  transform: translate(-50%, -50%);
}

.page-no {
  position: absolute;
  bottom: 10px;
  left: 50%;
  color: #8a8a8a;
  font-size: 11px;
  transform: translateX(-50%);
}
</style>
