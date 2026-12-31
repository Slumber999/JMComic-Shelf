<script setup lang="ts">
import ReaderScrollbar from './ReaderScrollbar.vue'
import { hasVisibleOverlay, dismissOverlay } from '../desktopOverlay.ts'
import PdfFailure from '../reader/PdfFailure.vue'
import type { ReaderChapter as PdfChapter } from '../bindings.ts'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { showError } from '../errors.ts'
import { Comic, commands, ReaderComic } from '../bindings.ts'
import { NButton, NIcon, NSelect, NSlider, SelectProps } from 'naive-ui'
import {
  PhCaretDoubleLeft,
  PhCaretDoubleRight,
  PhCaretLeft,
  PhCaretRight,
  PhChatCircleDots,
  PhX,
} from '@phosphor-icons/vue'
import { getProgress, markChapterRead, saveProgress as saveReaderProgress } from './progress.ts'
import { recordLocalHistory } from './history.ts'
import { readerPageUrl } from './protocol.ts'
import { useReaderWidthRuler } from './readerWidth.ts'
import { useI18n } from '../i18n.ts'
import { useChapterLoader } from './useChapterLoader.ts'
import ReaderPage from './ReaderPage.vue'
import FavoriteButton from '../components/FavoriteButton.vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { captureAnchor } from './scrollAnchor.ts'
import { pageAtOffset } from './pageAtOffset.ts'
import CommentDrawer from './CommentDrawer.vue'
import type { CommentTarget } from '../comments/useComments.ts'

// 传 comic 表示本地库存（本地优先），只传 comicId 表示可以从网络读
const props = defineProps<{ comic?: Comic; comicId?: number; keepSessionOnUnmount?: boolean }>()
const showing = defineModel<boolean>('showing', { required: true })

const { t } = useI18n()

type ReadingMode = 'paged' | 'scroll'

const readerComic = ref<ReaderComic>()
const chapterIndex = ref<number>(0)
const pageIndex = ref<number>(0)
// 默认用上下滑动
const readingMode = ref<ReadingMode>('scroll')
const opening = ref<boolean>(false)
const { preparing, chapterFailed, blockNums, cancelChapter, loadChapter } = useChapterLoader(showError)
/// 阅读器的收藏按钮只用来取初始状态，后续状态由 FavoriteButton 自己维护
const isFavorite = ref<boolean>(false)
/// 评论抽屉
const commentDrawerShowing = ref<boolean>(false)
/// 评论用的漫画 id：本地库存走 comic.id，在线阅读走 comicId
const commentComicId = computed(() => props.comicId ?? props.comic?.id)
/// 评论抽屉的目标；拿不到 id（都不传）就没有评论可看
const commentTarget = computed<CommentTarget | undefined>(() =>
  commentComicId.value === undefined ? undefined : { kind: 'comic', id: commentComicId.value },
)

let closed = true
const scrollContainer = ref<HTMLElement>()
// 滚动模式才接管滚轮：翻页模式的滚轮要留给翻页
let lastFlipAt = 0
let scrollRaf = 0

// 协议地址统一在 protocol.ts 里拼
const pageUrl = readerPageUrl

const chapters = computed(() => readerComic.value?.chapters ?? [])
/// 评论抽屉的章节表：跟着阅读器章节顺序，默认看当前这一话的评论
const commentChapters = computed(() => chapters.value.map((chapter) => ({ title: chapter.title })))
const currentChapter = computed(() => chapters.value[chapterIndex.value])
const pageCount = computed(() => currentChapter.value?.pageCount ?? 0)
/// 打开 + 准备章节都算加载中：这段里 pageCount 还是 0，不能当成"没有图片"
const loadingChapter = computed(() => opening.value || preparing.value)

const chapterOptions = computed<SelectProps['options']>(() =>
  chapters.value.map((chapter, index) => ({
    label: t('reader.chapterOption', { index: index + 1, title: chapter.title, pages: chapter.pageCount }),
    value: index,
  })),
)

const pageUrls = computed<string[]>(() => {
  const chapter = currentChapter.value
  if (chapter === undefined) {
    return []
  }
  return Array.from({ length: chapter.pageCount }, (_, index) => pageUrl(chapter.token, index))
})

const comicId = computed(() => props.comic?.id ?? props.comicId ?? 0)
const comicTitle = computed(() => props.comic?.name ?? readerComic.value?.title ?? '')
const hasMultipleChapters = computed(() => chapters.value.length > 1)
const prevChapterTitle = computed(() => {
  const chapter = chapters.value[chapterIndex.value - 1]
  return chapter === undefined ? t('reader.firstChapter') : t('reader.prevChapter', { title: chapter.title })
})
const nextChapterTitle = computed(() => {
  const chapter = chapters.value[chapterIndex.value + 1]
  return chapter === undefined ? t('reader.lastChapter') : t('reader.nextChapter', { title: chapter.title })
})
const prevDisabled = computed(() => pageIndex.value === 0 && chapterIndex.value === 0)
const nextDisabled = computed(
  () => pageIndex.value === pageCount.value - 1 && chapterIndex.value === chapters.value.length - 1,
)

// ---------- 打开 / 关闭 ----------

watch(
  showing,
  async (value) => {
    if (value) {
      await open()
    } else {
      await close()
    }
  },
  // 组件挂载时 showing 可能已经是 true
  { immediate: true },
)

async function open() {
  opening.value = true
  closed = false
  // 每次打开都用上下滑动
  readingMode.value = 'scroll'

  let result =
    props.comic !== undefined
      ? await commands.openComicReader(props.comic)
      : await commands.openReaderById(props.comicId ?? 0)

  if (closed) return
  // 目录已移动时按 ID 重新查找。损坏的 PDF 由用户选择是否在线阅读。
  if (result.status === 'error' && props.comic !== undefined) {
    console.error(result.error)
    result = await commands.openReaderById(props.comic.id)
    if (closed) return
  }

  if (result.status === 'error') {
    opening.value = false
    console.error(result.error)
    showError(result.error)
    showing.value = false
    return
  }

  readerComic.value = result.data
  restoreProgress()

  // 收藏状态：本地库存的 comic 自带；只传 comicId 时后台查一次，别挡住章节加载
  if (props.comic !== undefined) {
    isFavorite.value = props.comic.is_favorite
  } else if (!result.data.chapters.some((chapter) => chapter.pdf || chapter.cbz)) {
    void commands.getComic(comicId.value).then((comicResult) => {
      if (comicResult.status === 'ok') {
        isFavorite.value = comicResult.data.is_favorite
      }
    })
  }

  opening.value = false
  if (!(await loadChapter(currentChapter.value)) || closed) return
  saveProgress()

  await nextTick()
  scrollToCurrentPage()
  markCurrentChapterRead()
}

/// 退出阅读：释放后端缓存
/// 可能被 watcher 和 onBeforeUnmount 同时触发，用 closed 保证只执行一次
async function close() {
  if (closed) {
    return
  }
  closed = true
  cancelChapter()

  readerComic.value = undefined
  chapterIndex.value = 0
  pageIndex.value = 0
  // 阅读窗口里换漫画会重建组件：新会话不能被旧实例的卸载清掉
  if (props.keepSessionOnUnmount !== true) {
    await commands.closeReader()
  }
}

/// 恢复进度：单章短篇不记进度，多章漫画也只恢复到章节开头
function restoreProgress() {
  if (chapters.value.length <= 1) {
    return
  }

  const progress = getProgress(comicId.value)
  if (progress === undefined) {
    return
  }
  chapterIndex.value = Math.min(Math.max(progress.chapter, 0), chapters.value.length - 1)
}

/// 记进度：只记到章节，单章漫画由 progress.ts 直接忽略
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
  if (closed || loadingChapter.value || chapterFailed.value || pageCount.value === 0) {
    return
  }
  markChapterRead(comicId.value, chapterIndex.value)
  recordLocalHistory({
    comicId: comicId.value,
    comicTitle: comicTitle.value,
    chapter: chapterIndex.value,
    chapterTitle: chapters.value[chapterIndex.value]?.title ?? '',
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

  nextTick(() => {
    scrollToCurrentPage()
  })
}

function readOnline(chapter: PdfChapter, token: number) {
  if (closed || currentChapter.value !== chapter || (!chapter.pdf && !chapter.cbz)) return
  Object.assign(chapter, { token, online: true, pdf: false, cbz: false, ratios: [], pageCount: 0 })
  void goToChapter(chapterIndex.value)
}

async function goToChapter(index: number) {
  const count = chapters.value.length
  if (count === 0) {
    return
  }

  chapterIndex.value = Math.min(Math.max(index, 0), count - 1)
  pageIndex.value = 0

  if (!(await loadChapter(currentChapter.value)) || closed) return

  saveProgress()

  await nextTick()
  scrollToCurrentPage()
  markCurrentChapterRead()
}

function nextPage() {
  if (pageIndex.value < pageCount.value - 1) {
    goToPage(pageIndex.value + 1)
  } else if (chapterIndex.value < chapters.value.length - 1) {
    void goToChapter(chapterIndex.value + 1)
  }
}

function prevPage() {
  if (pageIndex.value > 0) {
    goToPage(pageIndex.value - 1)
  } else if (chapterIndex.value > 0) {
    void goToChapter(chapterIndex.value - 1)
  }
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

/// 当前正在看的那一页：和 scrollToCurrentPage 用同一个 data-page-index 取值
function currentPageElement(): HTMLElement | null {
  const container = scrollContainer.value
  if (container === undefined) {
    return null
  }
  return container.querySelector<HTMLElement>(`[data-page-index="${pageIndex.value}"]`)
}

const viewportWidth = ref(0)
watch(scrollContainer, (container, _, cleanup) => {
  if (!container) return
  const resize = () => { viewportWidth.value = container.clientWidth }
  const observer = new ResizeObserver(resize)
  observer.observe(container)
  resize()
  cleanup(() => observer.disconnect())
})

function preservePosition() {
  if (readingMode.value !== 'scroll') return
  const restore = captureAnchor(scrollContainer.value)
  // 子组件在发出 resizing 后才切换到真实尺寸。
  if (restore) queueMicrotask(() => void nextTick(restore))
}

// ---------- 交互 ----------

function onWheel(event: WheelEvent) {
  if (
    readingMode.value !== 'paged' ||
    event.ctrlKey ||
    event.deltaY === 0 ||
    loadingChapter.value ||
    chapterFailed.value
  ) {
    return
  }

  const container = scrollContainer.value
  if (container === undefined) {
    return
  }

  const now = Date.now()
  if (now - lastFlipAt < 150) {
    event.preventDefault()
    return
  }

  const atBottom = container.scrollTop + container.clientHeight >= container.scrollHeight - 2
  const atTop = container.scrollTop <= 2

  if (event.deltaY > 0 && atBottom) {
    lastFlipAt = now
    nextPage()
  } else if (event.deltaY < 0 && atTop) {
    lastFlipAt = now
    prevPage()
  }
}

function onScroll() {
  if (readingMode.value !== 'scroll') {
    return
  }

  if (scrollRaf !== 0) {
    return
  }

  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0
    const container = scrollContainer.value
    if (container === undefined) {
      return
    }

    if (readingMode.value !== 'scroll' || loadingChapter.value || chapterFailed.value || !pageCount.value) return
    const marker = container.scrollTop + container.clientHeight * 0.4
    pageIndex.value = pageAtOffset(container.children, marker)
  })
}

function onKeydown(event: KeyboardEvent) {
  if (
    !showing.value ||
    event.defaultPrevented ||
    event.isComposing ||
    event.altKey ||
    event.ctrlKey ||
    event.metaKey ||
    commentDrawerShowing.value ||
    hasVisibleOverlay() ||
    (event.target instanceof HTMLElement && event.target.closest('input, textarea, [contenteditable="true"]'))
  ) {
    return
  }

  if (event.key === ' ' && event.target instanceof HTMLButtonElement) return
  const isPaged = readingMode.value === 'paged'
  const step = (scrollContainer.value?.clientHeight ?? window.innerHeight) * 0.9

  switch (event.key) {
    case 'Escape':
      showing.value = false
      break
    case 'ArrowRight':
      nextPage()
      break
    case 'ArrowLeft':
      prevPage()
      break
    case 'ArrowDown':
    case 'PageDown':
    case ' ':
      if (isPaged) {
        nextPage()
      } else {
        scrollContainer.value?.scrollBy({ top: step, behavior: 'smooth' })
      }
      break
    case 'ArrowUp':
    case 'PageUp':
      if (isPaged) {
        prevPage()
      } else {
        scrollContainer.value?.scrollBy({ top: -step, behavior: 'smooth' })
      }
      break
    case 'Home':
      goToPage(0)
      break
    case 'End':
      goToPage(pageCount.value - 1)
      break
    case 'm':
    case 'M':
      readingMode.value = isPaged ? 'scroll' : 'paged'
      nextTick(scrollToCurrentPage)
      break
    default:
      return
  }

  event.preventDefault()
}

/// 切换阅读方式：窗口宽度不变（进入阅读时已经收到下限）
function setReadingMode(mode: ReadingMode) {
  readingMode.value = mode
  nextTick(scrollToCurrentPage)
}

/// 阅读区宽度（百分比）：拖刻度尺两端调整，漫画始终居中
const { readerWidth, rulerLeft, rulerRight, syncHandleLeft, startWidthDrag } = useReaderWidthRuler(scrollContainer, 100)

// 拖刻度尺改宽度：每页跟着变矮，总高度变短，scrollTop 不动内容却换了位置。
// watch 默认 pre flush：回调执行时 DOM 还是旧宽度，量的正是变化前的值
watch([readerWidth, viewportWidth], preservePosition)

watch(readingMode, () => void nextTick(syncHandleLeft))
// 章节切换后图片才渲染出来，宽度这时才量得准
watch(pageUrls, () => {
  void nextTick(syncHandleLeft)
})

function mouseBack(event: MouseEvent) {
  if (event.button !== 3) return
  event.preventDefault()
  if (commentDrawerShowing.value) commentDrawerShowing.value = false
  else if (hasVisibleOverlay()) dismissOverlay()
  else showing.value = false
}

onMounted(() => {
  window.addEventListener('mouseup', mouseBack)
  window.addEventListener('keydown', onKeydown)
  window.addEventListener('resize', syncHandleLeft)
  syncHandleLeft()
})

onBeforeUnmount(() => {
  cancelAnimationFrame(scrollRaf)
  window.removeEventListener('mouseup', mouseBack)
  window.removeEventListener('keydown', onKeydown)
  window.removeEventListener('resize', syncHandleLeft)
  // 组件卸载（例如上层把 v-if 关掉）也要释放缓存
  void close()
})
</script>

<template>
  <div v-if="showing" class="fixed inset-0 z-50 bg-white flex flex-col select-none">
    <!-- 顶部工具栏（窗口被收到600宽，排成两行更稳） -->
    <div class="relative z-20 flex flex-col gap-1 px-2 py-1.5 bg-black/85 text-white text-sm shrink-0">
      <div class="flex items-center gap-2">
        <n-button quaternary size="small" @click="showing = false">
          <template #icon>
            <n-icon size="18">
              <PhX />
            </n-icon>
          </template>
        </n-button>

        <span data-search-text="comic" class="truncate flex-1 font-medium" :title="comicTitle">{{ comicTitle }}</span>

        <span v-if="opening" class="text-orange-4 whitespace-nowrap">{{ t('reader.opening') }}</span>
        <span class="text-gray-400 whitespace-nowrap">{{ pageIndex + 1 }} / {{ pageCount || '…' }}</span>
      </div>

      <div class="flex items-center gap-1">
        <!-- 多章漫画才显示上一章/下一章 -->
        <n-button
          v-if="hasMultipleChapters"
          quaternary
          size="small"
          :disabled="chapterIndex === 0"
          :title="prevChapterTitle"
          @click="goToChapter(chapterIndex - 1)">
          <template #icon>
            <n-icon>
              <PhCaretDoubleLeft />
            </n-icon>
          </template>
        </n-button>

        <n-select
          v-if="chapters.length > 0"
          class="flex-1"
          size="small"
          :value="chapterIndex"
          :options="chapterOptions"
          :show-checkmark="false"
          @update:value="goToChapter($event)" />

        <n-button
          v-if="hasMultipleChapters"
          quaternary
          size="small"
          :disabled="chapterIndex === chapters.length - 1"
          :title="nextChapterTitle"
          @click="goToChapter(chapterIndex + 1)">
          <template #icon>
            <n-icon>
              <PhCaretDoubleRight />
            </n-icon>
          </template>
        </n-button>

        <n-button
          size="small"
          :type="readingMode === 'scroll' ? 'primary' : 'default'"
          @click="setReadingMode('scroll')">
          {{ t('reader.scrollMode') }}
        </n-button>
        <n-button size="small" :type="readingMode === 'paged' ? 'primary' : 'default'" @click="setReadingMode('paged')">
          {{ t('reader.pagedMode') }}
        </n-button>

        <!-- 和收藏按钮一样的默认带边框样式，抽屉打开时高亮 -->
        <n-button
          size="small"
          :type="commentDrawerShowing ? 'primary' : 'default'"
          :title="t('commentDrawer.title')"
          :disabled="commentComicId === undefined"
          @click="commentDrawerShowing = true">
          <template #icon>
            <n-icon size="18">
              <PhChatCircleDots />
            </n-icon>
          </template>
        </n-button>

        <FavoriteButton reader-window :comic="props.comic" :comic-id="comicId" :is-favorite="isFavorite" variant="button" />
      </div>
    </div>

    <!-- 宽度刻度尺：标出正文宽度，拖右端调整；和 Word 的标尺一个意思 -->
    <div class="relative h-2 shrink-0 select-none bg-black/85">
      <!-- 刻度线：每 10px 一道 -->
      <div
        class="absolute inset-x-0 top-0 h-1 opacity-30"
        style="
          background-image: repeating-linear-gradient(to right, rgba(255, 255, 255, 0.6) 0 1px, transparent 1px 10px);
        " />
      <!-- 标尺基线 -->
      <div class="absolute inset-x-0 bottom-0 h-px bg-white/25" />
      <!-- 左右边界标记 -->
      <div class="absolute bottom-0 h-1.5 w-px bg-white/50" :style="{ left: `${rulerLeft}px` }" />
      <div class="absolute bottom-0 h-1.5 w-px bg-white/50" :style="{ left: `${rulerRight}px` }" />
      <!-- 两端的拖动热区：内容居中，两边对称，拖哪边都一样 -->
      <div
        v-for="(edge, index) in [rulerLeft, rulerRight]"
        :key="index"
        class="absolute -bottom-1 top-0 w-3 -translate-x-1/2 cursor-ew-resize"
        :style="{ left: `${edge}px` }"
        :title="t('reader.widthHandle')"
        @pointerdown="startWidthDrag" />
    </div>
    <!-- 阅读区：外层只负责给把手定位，本身不滚动 -->
    <div class="relative flex-1 min-h-0 flex flex-col">
      <div
        ref="scrollContainer" style="overflow-anchor: none"
        class="flex-1 overflow-auto bg-white relative"
        :class="readingMode === 'paged' ? 'flex items-center justify-center' : 'flex flex-col items-center'"
        @wheel="onWheel"
        @scroll="onScroll">
        <div v-if="loadingChapter" class="flex flex-col items-center gap-5 py-20 text-gray-700">
          <span class="text-orange"><loading-spinner :size="14" /></span>
          <span class="text-gray-500">
            {{ preparing ? t('reader.preparing') : t('reader.openingShort') }}
          </span>
        </div>
        <n-button v-else-if="chapterFailed" @click="goToChapter(chapterIndex)">{{ t('common.retry') }}</n-button>
        <PdfFailure v-else-if="(currentChapter?.pdf || currentChapter?.cbz) && !pageCount" class="py-20" :chapter="currentChapter" @online="readOnline" />
        <div v-else-if="pageCount === 0" class="text-gray-500 py-20">{{ t('reader.noImages') }}</div>

        <!-- 左右翻页：只渲染当前页 -->
        <template v-else-if="readingMode === 'paged'">
          <!-- 固定按高度自适应：一屏完整显示一页 -->
          <ReaderPage
            :key="pageUrls[pageIndex]"
            :src="pageUrls[pageIndex]"
            :blocks="blockNums[pageIndex] ?? 0"
            nearby
            current
            :index="pageIndex"
            :paged-width="readerWidth"
            @ready="syncHandleLeft">
              <template v-if="(currentChapter?.pdf || currentChapter?.cbz)" #failure>
                <PdfFailure :chapter="currentChapter" @online="readOnline" />
              </template>
            </ReaderPage>
          <!-- 左右点击区 -->
          <div class="absolute inset-y-0 left-0 w-1/4 cursor-w-resize" @click="prevPage" />
          <div class="absolute inset-y-0 right-0 w-1/4 cursor-e-resize" @click="nextPage" />
        </template>

        <!-- 上下滑动：全部页 + 原生懒加载 -->
        <template v-else>
          <!-- 上下滑动：按宽度自适应，左右不留白，纵向滚完整页 -->
          <!-- 占位按常见比例撑开；图片加载成功后撤掉占位，高度由图片自身决定 -->
          <div
            v-for="(url, index) in pageUrls"
            :key="url"
            :data-page-index="index"
            data-content-edge
            class="mx-auto relative w-full shrink-0"
            :style="{ width: viewportWidth ? viewportWidth * readerWidth / 100 + 'px' : readerWidth + '%' }">
            <ReaderPage
              :ratio="currentChapter?.ratios?.[index]"
              @resizing="preservePosition"
              :src="url"
              :blocks="blockNums[index] ?? 0"
              :current="index === pageIndex"
              :nearby="Math.abs(index - pageIndex) <= 2"
              :index="index">
              <template v-if="(currentChapter?.pdf || currentChapter?.cbz)" #failure>
                <PdfFailure :chapter="currentChapter" @online="readOnline" />
              </template>
            </ReaderPage>
          </div>
        </template>
      </div>
      <ReaderScrollbar v-if="scrollContainer && readingMode === 'scroll'" :container="scrollContainer" />
    </div>

    <!-- 底部工具条：翻页模式下才有页码控制 -->
    <div
      v-if="readingMode === 'paged' && !loadingChapter && !chapterFailed && pageCount > 1"
      class="flex items-center gap-2 px-3 py-1.5 bg-white border-t border-gray-200 shrink-0">
      <n-button size="small" @click="prevPage" :disabled="prevDisabled">
        <template #icon>
          <n-icon>
            <PhCaretLeft />
          </n-icon>
        </template>
      </n-button>

      <n-slider
        class="flex-1"
        :value="pageIndex"
        :min="0"
        :max="Math.max(pageCount - 1, 0)"
        :step="1"
        :tooltip="false"
        @update:value="goToPage($event)" />

      <n-button size="small" @click="nextPage" :disabled="nextDisabled">
        <template #icon>
          <n-icon>
            <PhCaretRight />
          </n-icon>
        </template>
      </n-button>
    </div>

    <!-- 评论抽屉：自下而上弹出 -->
    <CommentDrawer
      v-if="commentTarget !== undefined"
      v-model:showing="commentDrawerShowing"
      :target="commentTarget"
      :chapters="commentChapters"
      :chapter-index="chapterIndex" />
  </div>
</template>

<style scoped>
img {
  user-select: none;
  -webkit-user-drag: none;
}
</style>
