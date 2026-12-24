<script setup lang="ts">
import NovelLayout from '../reader/NovelLayout.vue'
import { useNovelAppearance } from '../reader/novelAppearance.ts'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { commands } from '../bindings.ts'
import { PhArrowClockwise, PhX } from '@phosphor-icons/vue'
import type { NovelReaderTarget } from '../types.ts'
import { showError } from '../errors.ts'
import { useI18n } from '../i18n.ts'
import { novelParagraphs } from '../reader/novelText.ts'
import { saveNovelProgress } from '../reader/novelProgress.ts'
import type { CommentTarget } from '../comments/useComments.ts'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import MobileCommentSheet from './components/MobileCommentSheet.vue'
import ReaderProgressBar from './components/ReaderProgressBar.vue'
import ReaderRail from './components/ReaderRail.vue'
import { readerHand } from './useReaderHand.ts'
import { useOverlayLayer } from './useNavStack.ts'

/// 手机小说阅读器：正文上下滚动，操作栏竖排在左右一侧，底部进度条按整本章节数定位
const props = defineProps<{ target: NovelReaderTarget }>()
const showing = defineModel<boolean>('showing', { required: true })

const { t } = useI18n()

/// 正文接口的 lang：官方用 "0" 表示原文（实测 0/1 返回同一份正文）
const CHAPTER_LANG = '0'

const chapters = computed(() => props.target.chapters)
const chapterIndex = ref<number>(0)
const chapterTitle = ref<string>('')
const content = ref<string>('')
/// 正文加载中（打开 + 换章）
const opening = ref<boolean>(true)
/// 正文接口报错：和「取到了但正文为空」区分显示
const failed = ref<boolean>(false)

const paragraphs = computed(() => novelParagraphs(content.value))
const commentTarget = computed<CommentTarget>(() => ({ kind: 'novel', id: props.target.nid }))

const scrollContainer = ref<HTMLElement>()
const { appearance, readingStyle, layoutOpen, updateAppearance } = useNovelAppearance(scrollContainer, showing)
useOverlayLayer(layoutOpen)
const contentEl = ref<HTMLElement | null>(null)
const commentDrawerShowing = ref<boolean>(false)
const chapterSheetShowing = ref<boolean>(false)
/// 章节目录面板单独占一层历史：返回只关目录
useOverlayLayer(chapterSheetShowing)

const barVisible = ref<boolean>(true)
/// 进度条按「本章正文按视口高度分页」定位：视口高 / 正文总高 / 当前滚动位置
const viewportHeight = ref<number>(0)
const contentHeight = ref<number>(0)
const scrollTop = ref<number>(0)
let metricsObserver: ResizeObserver | undefined

let closed = true
/// 正文请求序号：只有最后一次请求的响应能写状态
let requestSeq = 0
let scrollRaf = 0

// ---------- 控件显隐 ----------

/// 显隐只由「点正文空白区」的 toggleBar 控制：不自动淡出，滚动 / 切章也不改它
function showBar() {
  barVisible.value = true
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

// ---------- 打开 / 关闭 ----------

watch(
  showing,
  (value) => {
    if (value) {
      void open()
    } else {
      close()
    }
  },
  { immediate: true },
)

// 浮层不重建组件，同一个实例换目标（例如详情里点另一章）时重新加载
watch(
  () => props.target,
  () => {
    if (showing.value) {
      void open()
    }
  },
)

async function open() {
  closed = false
  barVisible.value = true
  showBar()
  const last = Math.max(chapters.value.length - 1, 0)
  await goToChapter(Math.min(Math.max(props.target.index, 0), last))
}

function close() {
  if (closed) {
    return
  }
  closed = true
  saveCurrentProgress()
  content.value = ''
}

function saveCurrentProgress() {
  if (chapters.value.length === 0) {
    return
  }
  saveNovelProgress(props.target.nid, {
    chapter: chapterIndex.value,
    chapterTitle: chapterTitle.value,
    novelTitle: props.target.novelTitle,
    totalChapters: chapters.value.length,
  })
}

// ---------- 正文 ----------

async function goToChapter(index: number) {
  const chapter = chapters.value[index]
  if (chapter === undefined) {
    return
  }

  const seq = ++requestSeq
  chapterIndex.value = index
  // 换章先清空，加载过程中不要把上一章的正文留在屏幕上
  content.value = ''
  chapterTitle.value = chapter.title
  opening.value = true
  failed.value = false
  scrollTop.value = 0

  const result = await commands.getNovelChapter(chapter.ncid, CHAPTER_LANG)
  // 又换了章或已经关掉阅读器：这份响应作废，不写任何状态
  if (seq !== requestSeq || closed) {
    return
  }
  opening.value = false

  if (result.status === 'error') {
    console.error(result.error)
    showError(result.error)
    failed.value = true
    return
  }

  content.value = result.data.content ?? ''
  chapterTitle.value = result.data.title !== undefined && result.data.title !== '' ? result.data.title : chapter.title
  saveCurrentProgress()

  await nextTick()
  scrollContainer.value?.scrollTo({ top: 0 })
  measure()
}

async function retryChapter() {
  failed.value = false
  await goToChapter(chapterIndex.value)
}

function prevChapter() {
  if (chapterIndex.value > 0) {
    void goToChapter(chapterIndex.value - 1)
  }
}

function nextChapter() {
  if (chapterIndex.value < chapters.value.length - 1) {
    void goToChapter(chapterIndex.value + 1)
  }
}

function pickChapter(index: number) {
  chapterSheetShowing.value = false
  if (index === chapterIndex.value) {
    showBar()
    return
  }
  void goToChapter(index)
}

// ---------- 进度条：当前章节内的分页进度（正文按视口高度分页，不跨章） ----------

/// 视口高度 / 正文总高：正文总高按视口高切分，至少 1 页
const pageCount = computed(() => {
  if (viewportHeight.value <= 0) {
    return 0
  }
  return Math.max(1, Math.ceil(contentHeight.value / viewportHeight.value))
})

const pageIndex = computed(() => {
  const count = pageCount.value
  const scrollable = contentHeight.value - viewportHeight.value
  if (count <= 1 || scrollable <= 0) {
    return 0
  }
  const ratio = Math.min(1, Math.max(0, scrollTop.value / scrollable))
  return Math.min(count - 1, Math.round(ratio * (count - 1)))
})

const pageProgress = computed(() => {
  const count = pageCount.value
  return count <= 1 ? 0 : pageIndex.value / (count - 1)
})

const progressChapterTitle = computed(() => chapterTitle.value)

const progressPageLabel = computed(() =>
  pageCount.value > 0 ? t('mobile.readerPageOf', { page: pageIndex.value + 1, total: pageCount.value }) : '',
)

function pageAtRatio(ratio: number): number {
  const count = pageCount.value
  if (count <= 1) {
    return 1
  }
  return Math.min(count, Math.max(1, Math.round(Math.min(1, Math.max(0, ratio)) * (count - 1)) + 1))
}

function scrollToPage(page: number) {
  const container = scrollContainer.value
  const count = pageCount.value
  if (container === undefined || count <= 1) {
    return
  }
  const scrollable = Math.max(0, contentHeight.value - viewportHeight.value)
  container.scrollTop = ((page - 1) / (count - 1)) * scrollable
  onScroll()
}

function measure() {
  const container = scrollContainer.value
  if (container === undefined) {
    return
  }
  viewportHeight.value = container.clientHeight
  contentHeight.value = container.scrollHeight
}

function onScroll() {
  if (scrollRaf !== 0) {
    return
  }
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0
    const container = scrollContainer.value
    if (container === undefined) {
      return
    }
    scrollTop.value = container.scrollTop
    // 正文回流（换章、字体、图片）会改总高：分页范围跟着更新
    if (container.scrollHeight !== contentHeight.value) {
      contentHeight.value = container.scrollHeight
    }
  })
}

function onSeekPreview(ratio: number) {
  scrollToPage(pageAtRatio(ratio))
}

function onSeek(ratio: number) {
  scrollToPage(pageAtRatio(ratio))
  showBar()
}

/// 单击正文切换控件显隐；正文里的选区/点击不额外拦
function onContentClick() {
  toggleBar()
}

// ---------- 生命周期 ----------

watch(
  [scrollContainer, contentEl],
  ([container, article]) => {
    metricsObserver?.disconnect()
    metricsObserver = undefined
    if (container === undefined) {
      return
    }
    measure()
    metricsObserver = new ResizeObserver(measure)
    metricsObserver.observe(container)
    if (article !== null && article !== undefined) {
      metricsObserver.observe(article)
    }
  },
  { flush: 'post' },
)

onMounted(() => {
  showBar()
  measure()
})

onBeforeUnmount(() => {
  metricsObserver?.disconnect()
  metricsObserver = undefined
  if (scrollRaf !== 0) {
    cancelAnimationFrame(scrollRaf)
    scrollRaf = 0
  }
  close()
})
</script>

<template>
  <div v-if="showing" :style="readingStyle" class="reader">
    <div ref="scrollContainer" class="reader-scroll" @scroll="onScroll" @click="onContentClick">
      <div v-if="opening" class="center-hint">
        <loading-spinner :size="14" />
        <span>{{ t('novel.loadingChapter') }}</span>
      </div>

      <div v-else-if="failed" class="center-hint">
        <span>{{ t('novel.chapterFailed') }}</span>
        <button class="retry-btn" type="button" @click="retryChapter">{{ t('mobile.retry') }}</button>
      </div>

      <article v-else ref="contentEl" class="novel-body">
        <h2 class="novel-title">{{ chapterTitle }}</h2>
        <p v-if="paragraphs.length === 0" class="novel-empty">{{ t('novel.emptyChapter') }}</p>
        <p v-for="(paragraph, index) in paragraphs" :key="index" class="novel-paragraph">{{ paragraph }}</p>
      </article>
    </div>

    <header class="reader-head" :class="{ hidden: !barVisible || layoutOpen }">
      <span class="head-title">{{ props.target.novelTitle }}</span>
      <span class="head-chapter">{{ chapterTitle }}</span>
    </header>

    <reader-rail
      :hand="readerHand"
      :hidden="!barVisible || layoutOpen"
      :prev-disabled="chapterIndex === 0"
      :next-disabled="chapterIndex >= chapters.length - 1"
      :comments-disabled="false"
      @prev="prevChapter"
      @catalog="chapterSheetShowing = true"
      @comments="commentDrawerShowing = true"
      @next="nextChapter" />

    <!-- 底部固定栏：进度条紧贴在一排按钮上方，点正文一起收起/唤出 -->
    <div class="reader-dock" :class="{ hidden: !barVisible || layoutOpen }">
      <!-- 单页章节没有可拖动的页进度，直接不显示 -->
      <div v-if="pageCount > 1" class="reader-progress">
        <reader-progress-bar
          :value="pageProgress"
          :chapter-count="0"
          :chapter-title="progressChapterTitle"
          :page-label="progressPageLabel"
          @preview="onSeekPreview"
          @seek="onSeek" />
      </div>

      <div class="reader-tools" :class="readerHand === 'left' ? 'hand-left' : 'hand-right'">
        <button class="tool" type="button" @click="showing = false">
          <ph-x :size="22" />
          <span>{{ t('mobile.back') }}</span>
        </button>
        <button class="tool" type="button" @click="layoutOpen = true">
          <strong style="font-size: 18px; line-height: 22px">Aa</strong>
          <span>{{ t('novel.layout') }}</span>
        </button>
        <button class="tool" type="button" @click="retryChapter">
          <ph-arrow-clockwise :size="22" />
          <span>{{ t('mobile.retry') }}</span>
        </button>
      </div>
    </div>

    <div v-if="chapterSheetShowing" class="sheet-mask" @pointerdown.self="chapterSheetShowing = false">
      <section class="sheet">
        <header class="sheet-head">
          <span>{{ t('novel.catalog') }}</span>
          <button class="sheet-close" type="button" :aria-label="t('mobile.back')" @click="chapterSheetShowing = false">
            <ph-x :size="20" />
          </button>
        </header>
        <div class="sheet-list">
          <button
            v-for="(chapter, index) in chapters"
            :key="chapter.ncid"
            class="sheet-item"
            :class="{ current: index === chapterIndex }"
            type="button"
            @click="pickChapter(index)">
            <span class="sheet-index">{{ index + 1 }}</span>
            <span class="sheet-title">{{ chapter.title === '' ? t('novel.noTitle') : chapter.title }}</span>
          </button>
        </div>
      </section>
    </div>

    <MobileCommentSheet v-model:showing="commentDrawerShowing" :target="commentTarget" />
    <NovelLayout v-if="layoutOpen" mobile :value="appearance" @change="updateAppearance" @close="layoutOpen = false" />
  </div>
</template>

<style scoped>
.reader {
  position: fixed;
  inset: 0;
  z-index: 50;
  overflow: hidden;
  background: var(--novel-bg);
  color: var(--novel-text);
  user-select: none;
  -webkit-user-select: none;
}

.reader-scroll {
  position: absolute;
  inset: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  -webkit-overflow-scrolling: touch;
  scrollbar-width: thin;
  scrollbar-color: rgb(255 255 255 / 26%) transparent;
}

.reader-scroll::-webkit-scrollbar {
  width: 4px;
}

.reader-scroll::-webkit-scrollbar-thumb {
  border-radius: 2px;
  background: rgb(255 255 255 / 26%);
}

.center-hint {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  padding: 80px 0;
  color: #8a8a8a;
  font-size: 13px;
}

.retry-btn {
  padding: 8px 18px;
  border: 1px solid #ff7a00;
  border-radius: 999px;
  background: none;
  color: #ff9c47;
  font-size: 13px;
}

.novel-body {
  box-sizing: border-box;
  width: 100%;
  max-width: 46em;
  margin-inline: auto;
  padding: calc(56px + env(safe-area-inset-top)) 18px calc(132px + env(safe-area-inset-bottom));
  font-size: var(--novel-size);
  line-height: var(--novel-spacing);
}

.novel-title {
  margin: 0 0 16px;
  color: inherit;
  font-size: 1.15em;
  font-weight: 500;
  text-align: center;
}

.novel-paragraph {
  margin: 0 0 10px;
  color: inherit;
  text-align: justify;
  word-break: break-word;
}

.novel-empty {
  color: #8a8a8a;
  text-align: center;
}

.reader-head {
  position: absolute;
  top: 0;
  right: 0;
  left: 0;
  z-index: 7;
  display: flex;
  flex-direction: column;
  gap: 1px;
  padding: calc(6px + env(safe-area-inset-top)) 14px 8px;
  background: var(--novel-bg);
  border-bottom: 1px solid #8883;
  opacity: 1;
  transition: opacity 0.2s ease;
  pointer-events: none;
}

.reader-head.hidden {
  opacity: 0;
}

.head-title {
  overflow: hidden;
  color: inherit;
  font-size: 13px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.head-chapter {
  overflow: hidden;
  color: inherit;
  opacity: 0.75;
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 底部固定栏：整条贴底，进度条在它上面；显隐时一起淡出，不改变滚动区高度 */
.reader-dock {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 8;
  padding-bottom: env(safe-area-inset-bottom);
  border-top: 1px solid rgb(255 255 255 / 8%);
  background: #141414;
  opacity: 1;
  transform: translateY(0);
  transition:
    opacity 0.2s ease,
    transform 0.2s ease;
}

.reader-dock.hidden {
  pointer-events: none;
  opacity: 0;
  transform: translateY(10px);
}

.reader-progress {
  padding: 6px 12px 2px;
}

.reader-tools {
  display: flex;
  align-items: stretch;
  gap: 4px;
  padding: 2px 8px 6px;
}

/* 左右手只换这一排按钮贴在左边还是右边 */
.reader-tools.hand-right {
  justify-content: flex-end;
}

.reader-tools.hand-left {
  justify-content: flex-start;
}

.tool {
  display: flex;
  flex: 0 0 auto;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  min-width: 56px;
  min-height: 46px;
  padding: 2px 0;
  border: none;
  border-radius: 10px;
  background: none;
  color: #fff;
  font-size: 10px;
}

.tool:active {
  background: rgb(255 255 255 / 14%);
}

.sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 60;
  display: flex;
  align-items: flex-end;
  background: rgb(0 0 0 / 45%);
}

.sheet {
  display: flex;
  flex-direction: column;
  width: 100%;
  max-height: 72%;
  padding-bottom: env(safe-area-inset-bottom);
  border-radius: 16px 16px 0 0;
  background: #fff;
  color: #222;
}

.sheet-head {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: space-between;
  padding: 10px 14px;
  border-bottom: 1px solid #f0f0f0;
  font-size: 15px;
  font-weight: 600;
}

.sheet-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: none;
  border-radius: 50%;
  background: #f4f4f4;
  color: #333;
}

.sheet-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 4px 0;
}

.sheet-item {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 48px;
  padding: 6px 14px;
  border: none;
  border-bottom: 1px solid #f6f6f6;
  background: none;
  color: inherit;
  text-align: left;
}

.sheet-item.current {
  background: #fff2e6;
  color: #d96200;
}

.sheet-index {
  flex: 0 0 auto;
  width: 40px;
  color: #aaa;
  font-size: 11px;
  text-align: right;
}

.sheet-title {
  flex: 1;
  overflow: hidden;
  font-size: 13px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>