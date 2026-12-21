<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { PhArrowUp, PhBooks, PhCrop, PhSquaresFour, PhTrash } from '@phosphor-icons/vue'
import { useDialog, useMessage } from 'naive-ui'
import { commands, type GalleryItem } from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { PROTOCOL_BASE } from '../../reader/protocol.ts'
import { useOverlayLayer } from '../useNavStack.ts'
import { useScreenScroll } from '../useScrollHost.ts'
import type { DetailTarget, MobileScreen } from '../useNavStack.ts'

/// 画廊浏览模式：单列下滑 / 双列下滑
type GalleryMode = 'single' | 'double'
const MODE_KEY = 'view:galleryMode'

function readMode(): GalleryMode {
  try {
    const saved = localStorage.getItem(MODE_KEY)
    if (saved === 'single' || saved === 'double') {
      return saved
    }
  } catch {
    // 忽略 localStorage 读取失败
  }
  return 'double'
}

const emit = defineEmits<{ navigate: [screen: MobileScreen, detail?: DetailTarget] }>()
const { t } = useI18n()
const message = useMessage()
const dialog = useDialog()
const { scrollToTop } = useScreenScroll()

const items = ref<GalleryItem[]>([])
const loading = ref(false)

/// 双列按「下一张放到当前较矮的一列」排，保证越靠上的越新
const doubleColumns = computed<GalleryItem[][]>(() => {
  const columns: GalleryItem[][] = [[], []]
  const heights = [0, 0]
  for (const item of items.value) {
    const column = heights[0] <= heights[1] ? 0 : 1
    columns[column].push(item)
    const ratio = item.width > 0 && item.height > 0 ? item.height / item.width : 1.4
    heights[column] += ratio + 0.06
  }
  return columns
})
const mode = ref<GalleryMode>(readMode())
const selected = ref<GalleryItem>()
/// 必须是可写 ref：useOverlayLayer 关闭时会写 false，computed 写不进去，返回键就失效
const viewerShowing = ref(false)
useOverlayLayer(viewerShowing)
watch(viewerShowing, (showing) => {
  if (!showing) {
    selected.value = undefined
  }
})

const modeOrder: GalleryMode[] = ['single', 'double']
const modeLabel = computed(() =>
  mode.value === 'single' ? t('mobile.galleryModeSingle') : t('mobile.galleryModeDouble'),
)

function toggleMode() {
  const index = modeOrder.indexOf(mode.value)
  mode.value = modeOrder[(index + 1) % modeOrder.length]
  try {
    localStorage.setItem(MODE_KEY, mode.value)
  } catch {
    // 忽略写入失败
  }
}

async function load() {
  loading.value = true
  try {
    const result = await commands.galleryList()
    if (result.status === 'error') {
      showError(result.error)
      items.value = []
      return
    }
    items.value = result.data
  } catch (error) {
    console.error(error)
    showError({ err_title: t('mobile.galleryLoadFailed'), message: String(error), code: 'unknown' })
  } finally {
    loading.value = false
  }
}

function imageUrl(item: GalleryItem): string {
  return `${PROTOCOL_BASE}/gallery/${item.id}?v=${item.updatedAt ?? 0}`
}

function resetViewerScroll() {
  const slides = stageEl.value?.querySelectorAll<HTMLElement>('.viewer-slide')
  slides?.[1]?.scrollTo({ top: 0 })
}
function openViewer(item: GalleryItem) {
  resetZoom()
  dragX.value = 0
  selected.value = item
  viewerShowing.value = true
  void nextTick(resetViewerScroll)
}

function closeViewer() {
  viewerShowing.value = false
}

function jumpToComic() {
  const item = selected.value
  if (item === undefined) return
  closeViewer()
  emit('navigate', 'detail', { comicId: item.comicId, title: item.comicTitle })
}

function removeItem() {
  const item = selected.value
  if (item === undefined) return
  dialog.warning({
    title: t('mobile.galleryDelete'),
    content: t('mobile.galleryDeleteConfirm'),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: async () => {
      try {
        await commands.galleryRemove(item.id)
        const removedIndex = items.value.findIndex((entry) => entry.id === item.id)
        items.value = items.value.filter((entry) => entry.id !== item.id)
        if (items.value.length === 0) {
          closeViewer()
          return
        }
        // 删除后接替原位置：优先下一张，没有就上一张
        const nextIndex = Math.min(Math.max(removedIndex, 0), items.value.length - 1)
        selected.value = items.value[nextIndex]
        resetZoom()
        dragX.value = 0
        void nextTick(resetViewerScroll)
      } catch (error) {
        console.error(error)
        message.error(t('mobile.galleryDeleteFailed'))
      }
    },
  })
}

function readAsBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result ?? '')
      resolve(result.slice(result.indexOf(',') + 1))
    }
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(blob)
  })
}

async function saveToAlbum() {
  const item = selected.value
  if (item === undefined) return
  const bridge = galleryBridge()
  if (bridge?.saveImage === undefined) {
    message.warning(t('mobile.saveUnsupported'))
    return
  }
  try {
    const response = await fetch(imageUrl(item))
    const blob = await response.blob()
    const base64 = await readAsBase64(blob)
    const mime = blob.type === '' ? 'image/jpeg' : blob.type
    const ext = mime.includes('png') ? 'png' : mime.includes('webp') ? 'webp' : 'jpg'
    const chapter = item.chapterTitle === '' ? 'page' : item.chapterTitle.replace(/[\\/:*?"<>|]/g, '_')
    const name = `JM${item.comicId}_${chapter}_${item.pageIndex + 1}.${ext}`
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

// ---------- 裁剪 ----------
/// 裁剪只改 UI 坐标，点完成才回写原图
const cropMode = ref(false)
type GalleryBridge = {
  saveImage?: (base64: string, mime: string, name: string) => string
}

function galleryBridge(): GalleryBridge | undefined {
  return (window as Window & { JMGallery?: GalleryBridge }).JMGallery
}

const cropSaving = ref(false)
const cropFrameEl = ref<HTMLElement>()
const cropRect = ref({ left: 0, top: 0, width: 0, height: 0 })
useOverlayLayer(cropMode)

let cropDrag: {
  handle: string
  startX: number
  startY: number
  left: number
  top: number
  width: number
  height: number
} | undefined

const cropBoxStyle = computed(() => ({
  left: `${cropRect.value.left}px`,
  top: `${cropRect.value.top}px`,
  width: `${cropRect.value.width}px`,
  height: `${cropRect.value.height}px`,
}))

function startCrop() {
  resetZoom()
  cropMode.value = true
}

function cancelCrop() {
  cropMode.value = false
  cropDrag = undefined
}

function resetCrop() {
  const frame = cropFrameEl.value
  if (frame === undefined) return
  cropRect.value = { left: 0, top: 0, width: frame.clientWidth, height: frame.clientHeight }
}

function onCropImageLoad() {
  resetCrop()
}

function beginCropDrag(event: PointerEvent, handle: string) {
  if (cropSaving.value) return
  event.preventDefault()
  const rect = cropRect.value
  cropDrag = {
    handle,
    startX: event.clientX,
    startY: event.clientY,
    left: rect.left,
    top: rect.top,
    width: rect.width,
    height: rect.height,
  }
  window.addEventListener('pointermove', onCropDrag)
  window.addEventListener('pointerup', endCropDrag, { once: true })
}

function onCropDrag(event: PointerEvent) {
  const drag = cropDrag
  const frame = cropFrameEl.value
  if (drag === undefined || frame === undefined) return
  const maxWidth = frame.clientWidth
  const maxHeight = frame.clientHeight
  const minSize = 32
  const dx = event.clientX - drag.startX
  const dy = event.clientY - drag.startY
  let left = drag.left
  let top = drag.top
  let right = drag.left + drag.width
  let bottom = drag.top + drag.height
  if (drag.handle === 'move') {
    left = Math.min(Math.max(0, drag.left + dx), maxWidth - drag.width)
    top = Math.min(Math.max(0, drag.top + dy), maxHeight - drag.height)
    right = left + drag.width
    bottom = top + drag.height
  } else {
    if (drag.handle.includes('w')) left = Math.min(Math.max(0, drag.left + dx), right - minSize)
    if (drag.handle.includes('e')) right = Math.max(Math.min(maxWidth, right + dx), left + minSize)
    if (drag.handle.includes('n')) top = Math.min(Math.max(0, drag.top + dy), bottom - minSize)
    if (drag.handle.includes('s')) bottom = Math.max(Math.min(maxHeight, bottom + dy), top + minSize)
  }
  cropRect.value = { left, top, width: right - left, height: bottom - top }
}

function endCropDrag() {
  cropDrag = undefined
  window.removeEventListener('pointermove', onCropDrag)
}

async function confirmCrop() {
  const item = selected.value
  const frame = cropFrameEl.value
  if (item === undefined || frame === undefined || cropSaving.value) return
  const scaleX = item.width / frame.clientWidth
  const scaleY = item.height / frame.clientHeight
  const x = Math.round(cropRect.value.left * scaleX)
  const y = Math.round(cropRect.value.top * scaleY)
  const width = Math.max(16, Math.round(cropRect.value.width * scaleX))
  const height = Math.max(16, Math.round(cropRect.value.height * scaleY))
  cropSaving.value = true
  try {
    const result = await commands.galleryCrop(item.id, x, y, width, height)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    selected.value = result.data
    items.value = items.value.map((entry) => (entry.id === result.data.id ? result.data : entry))
    cropMode.value = false
    message.success(t('mobile.galleryCropDone'))
  } catch (error) {
    console.error(error)
    message.error(t('mobile.galleryCropFailed'))
  } finally {
    cropSaving.value = false
  }
}
// ---------- 双指缩放 ----------
const scale = ref(1)
const offsetX = ref(0)
const offsetY = ref(0)
const baseSize = ref({ width: 0, height: 0 })
let pinchDistance = 0
let pinchStartScale = 1
let dragStart: { x: number; y: number; offsetX: number; offsetY: number } | undefined

/// 轮播：轨道固定三格（上一张 / 当前 / 下一张），拖动时整条轨道平移
const stageEl = ref<HTMLElement>()
const dragX = ref(0)
const carouselAnimating = ref(false)
let carouselStartX = 0
let carouselStartY = 0
let carouselDragging = false
let swipeTimer: number | undefined
let pendingSwipe: GalleryItem | undefined

const currentIndex = computed(() => {
  const current = selected.value
  return current === undefined ? -1 : items.value.findIndex((item) => item.id === current.id)
})

const carouselSlides = computed(() => {
  const index = currentIndex.value
  if (index < 0) return []
  return [items.value[index - 1], items.value[index], items.value[index + 1]]
})

const trackStyle = computed(() => ({
  transform: `translate3d(calc(-33.3333% + ${dragX.value}px), 0, 0)`,
  transition: carouselAnimating.value ? 'transform 0.2s cubic-bezier(0.22, 0.61, 0.36, 1)' : 'none',
}))

const imageStyle = computed(() => ({
  transform: `translate(${offsetX.value}px, ${offsetY.value}px) scale(${scale.value})`,
}))

function resetZoom() {
  scale.value = 1
  offsetX.value = 0
  offsetY.value = 0
}

/// 记录当前图在 scale=1 时实际显示尺寸：缩放时用它把左右边界夹住
function onViewerImageLoad(event: Event, position: number) {
  if (position !== 1) return
  const image = event.target as HTMLImageElement
  const stageWidth = stageEl.value?.clientWidth ?? window.innerWidth
  if (image.naturalWidth === 0 || image.naturalHeight === 0) return
  // 图片按宽度铺满屏幕，长图允许纵向滚动，打开时从顶部开始
  const displayWidth = stageWidth
  baseSize.value = {
    width: displayWidth,
    height: image.naturalHeight * (displayWidth / image.naturalWidth),
  }
}

function clampOffsets() {
  const stageWidth = stageEl.value?.clientWidth ?? window.innerWidth
  const stageHeight = stageEl.value?.clientHeight ?? window.innerHeight
  const maxX = Math.max(0, (baseSize.value.width * scale.value - stageWidth) / 2)
  const maxY = Math.max(0, (baseSize.value.height * scale.value - stageHeight) / 2)
  offsetX.value = Math.min(maxX, Math.max(-maxX, offsetX.value))
  offsetY.value = Math.min(maxY, Math.max(-maxY, offsetY.value))
}

function minZoomScale(): number {
  const stageWidth = stageEl.value?.clientWidth ?? window.innerWidth
  if (baseSize.value.width <= 0) return 1
  return Math.max(1, stageWidth / baseSize.value.width)
}

function distanceOf(touches: TouchList): number {
  const first = touches[0]
  const second = touches[1]
  if (first === undefined || second === undefined) return 0
  return Math.hypot(first.clientX - second.clientX, first.clientY - second.clientY)
}

/// 新触摸立即结束上一段吸附动画：不必等动画播完才能滑下一张
function settleSwipe() {
  if (swipeTimer !== undefined) {
    window.clearTimeout(swipeTimer)
    swipeTimer = undefined
  }
  if (pendingSwipe !== undefined) {
    selected.value = pendingSwipe
    pendingSwipe = undefined
    void nextTick(resetViewerScroll)
  }
  carouselAnimating.value = false
  dragX.value = 0
}

function onTouchStart(event: TouchEvent) {
  settleSwipe()
  if (event.touches.length === 2) {
    pinchDistance = distanceOf(event.touches)
    pinchStartScale = Math.max(scale.value, minZoomScale())
    scale.value = pinchStartScale
    clampOffsets()
    dragStart = undefined
    carouselDragging = false
    return
  }
  if (scale.value === 1 && event.touches.length === 1) {
    carouselStartX = event.touches[0].clientX
    carouselStartY = event.touches[0].clientY
    carouselDragging = false
    dragX.value = 0
    return
  }
  if (scale.value > 1 && event.touches.length === 1) {
    dragStart = {
      x: event.touches[0].clientX,
      y: event.touches[0].clientY,
      offsetX: offsetX.value,
      offsetY: offsetY.value,
    }
  }
}

function onTouchMove(event: TouchEvent) {
  if (event.touches.length === 2 && pinchDistance > 0) {
    event.preventDefault()
    const next = (distanceOf(event.touches) / pinchDistance) * pinchStartScale
    scale.value = Math.min(4, Math.max(minZoomScale(), next))
    clampOffsets()
    return
  }
  if (scale.value === 1 && event.touches.length === 1 && !carouselDragging) {
    const dx = event.touches[0].clientX - carouselStartX
    const dy = event.touches[0].clientY - carouselStartY
    // 纵向滑动交给页面滚动；横向意图明确后才接管轮播
    if (Math.abs(dx) > 6 && Math.abs(dx) > Math.abs(dy) * 1.2) {
      carouselDragging = true
    } else {
      return
    }
  }
  if (carouselDragging && scale.value === 1 && event.touches.length === 1) {
    event.preventDefault()
    const width = stageEl.value?.clientWidth ?? window.innerWidth
    let dx = event.touches[0].clientX - carouselStartX
    if (dx > 0 && currentIndex.value <= 0) {
      dx = 0
    }
    if (dx < 0 && currentIndex.value >= items.value.length - 1) {
      dx = 0
    }
    dragX.value = Math.max(-width, Math.min(width, dx))
    return
  }
  if (dragStart !== undefined && scale.value > 1 && event.touches.length === 1) {
    event.preventDefault()
    offsetX.value = dragStart.offsetX + event.touches[0].clientX - dragStart.x
    offsetY.value = dragStart.offsetY + event.touches[0].clientY - dragStart.y
    clampOffsets()
  }
}

function onTouchEnd() {
  dragStart = undefined
  pinchDistance = 0
  if (carouselDragging && scale.value === 1) {
    carouselDragging = false
    const width = stageEl.value?.clientWidth ?? window.innerWidth
    const threshold = width * 0.12
    if (dragX.value < -threshold && currentIndex.value < items.value.length - 1) {
      commitSwipe(1, width)
    } else if (dragX.value > threshold && currentIndex.value > 0) {
      commitSwipe(-1, width)
    } else {
      carouselAnimating.value = true
      dragX.value = 0
      window.setTimeout(() => {
        carouselAnimating.value = false
      }, 280)
    }
    return
  }
  if (scale.value <= minZoomScale()) {
    resetZoom()
  }
}

function commitSwipe(delta: number, width: number) {
  const next = items.value[currentIndex.value + delta]
  if (next === undefined) return
  pendingSwipe = next
  carouselAnimating.value = true
  dragX.value = -delta * width
  swipeTimer = window.setTimeout(() => {
    swipeTimer = undefined
    settleSwipe()
  }, 200)
}

onMounted(() => void load())
</script>

<template>
  <section class="gallery">
    <div class="meta-row">
      <span class="count">{{ t('mobile.galleryCount', { count: items.length }) }}</span>
      <div class="meta-actions">
        <button
          class="mode"
          type="button"
          :aria-label="modeLabel"
          :title="modeLabel"
          @click="toggleMode">
          <ph-books v-if="mode === 'single'" :size="16" />
          <ph-squares-four v-else :size="16" />
        </button>
        <button
          class="back-top"
          type="button"
          :aria-label="t('mobile.backTop')"
          :title="t('mobile.backTop')"
          @click="scrollToTop">
          <ph-arrow-up :size="16" />
        </button>
      </div>
    </div>

    <div v-if="loading" class="empty">{{ t('common.loading') }}</div>
    <div v-else-if="items.length === 0" class="empty">{{ t('mobile.galleryEmpty') }}</div>
    <div v-else-if="mode === 'single'" class="gallery-single">
      <button
        v-for="item in items"
        :key="item.id"
        class="tile"
        type="button"
        @click="openViewer(item)">
        <img :src="imageUrl(item)" alt="" loading="lazy" />
      </button>
    </div>
    <div v-else class="gallery-double">
      <div v-for="(column, columnIndex) in doubleColumns" :key="columnIndex" class="gallery-column">
        <button
          v-for="item in column"
          :key="item.id"
          class="tile"
          type="button"
          @click="openViewer(item)">
          <img :src="imageUrl(item)" alt="" loading="lazy" />
        </button>
      </div>
    </div>

    <teleport to="body">
      <div v-if="viewerShowing && selected !== undefined" class="viewer" @click.self="closeViewer">
        <div v-if="!cropMode" class="viewer-info">
          <div class="viewer-title">{{ selected.comicTitle || `JM${selected.comicId}` }}</div>
          <div class="viewer-line">
            JM{{ selected.comicId }}
            <span v-if="selected.chapterTitle !== ''"> · {{ selected.chapterTitle }}</span>
            · {{ t('mobile.galleryPage', { page: selected.pageIndex + 1 }) }}
          </div>
        </div>
        <div v-if="cropMode" class="viewer-crop">
          <div ref="cropFrameEl" class="crop-frame">
            <img :src="imageUrl(selected)" alt="" @load="onCropImageLoad" draggable="false" />
            <div
              v-if="cropRect.width > 0"
              class="crop-box"
              :style="cropBoxStyle"
              @pointerdown="beginCropDrag($event, 'move')">
              <span class="crop-grid-v1" />
              <span class="crop-grid-v2" />
              <span class="crop-grid-h1" />
              <span class="crop-grid-h2" />
              <span class="crop-handle nw" @pointerdown.stop="beginCropDrag($event, 'nw')" />
              <span class="crop-handle n" @pointerdown.stop="beginCropDrag($event, 'n')" />
              <span class="crop-handle ne" @pointerdown.stop="beginCropDrag($event, 'ne')" />
              <span class="crop-handle e" @pointerdown.stop="beginCropDrag($event, 'e')" />
              <span class="crop-handle se" @pointerdown.stop="beginCropDrag($event, 'se')" />
              <span class="crop-handle s" @pointerdown.stop="beginCropDrag($event, 's')" />
              <span class="crop-handle sw" @pointerdown.stop="beginCropDrag($event, 'sw')" />
              <span class="crop-handle w" @pointerdown.stop="beginCropDrag($event, 'w')" />
            </div>
          </div>
        </div>
        <div
          v-else
          ref="stageEl"
          class="viewer-stage"
          :class="{ zoomed: scale > 1 }"
          @touchstart.passive="onTouchStart"
          @touchmove="onTouchMove"
          @touchend="onTouchEnd">
          <div class="viewer-track" :style="trackStyle">
            <div v-for="(item, position) in carouselSlides" :key="position" class="viewer-slide">
              <div v-if="item !== undefined" class="viewer-slide-inner">
                <img
                  :src="imageUrl(item)"
                  alt=""
                  :style="position === 1 ? imageStyle : undefined"
                  @load="onViewerImageLoad($event, position)"
                  draggable="false"
                  @dblclick="position === 1 ? (scale = scale > 1 ? 1 : 2.5) : undefined; offsetX = 0; offsetY = 0" />
              </div>
            </div>
          </div>
        </div>
        <div v-if="cropMode" class="viewer-actions">
          <button type="button" @click="cancelCrop">{{ t('common.cancel') }}</button>
          <button type="button" @click="resetCrop">{{ t('mobile.galleryCropReset') }}</button>
          <button class="primary" type="button" :disabled="cropSaving" @click="confirmCrop">
            {{ t('mobile.galleryCropConfirm') }}
          </button>
        </div>
        <div v-else class="viewer-actions">
          <button type="button" @click="jumpToComic">{{ t('mobile.galleryOpenComic') }}</button>
          <button type="button" @click="saveToAlbum">{{ t('mobile.gallerySaveAlbum') }}</button>
          <button class="danger" type="button" @click="removeItem">
            <ph-trash :size="15" />
          </button>
          <button class="close" type="button" :aria-label="t('mobile.galleryCrop')" @click="startCrop">
            <ph-crop :size="19" />
          </button>
        </div>
      </div>
    </teleport>
  </section>
</template>

<style scoped>

.gallery {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.meta-row {
  position: sticky;
  top: 0;
  z-index: 4;
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin: 0 -8px;
  padding: 6px 8px;
  background: #f5f5f6;
  box-shadow: 0 1px 0 #ececec;
}

.meta-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.count {
  color: #888;
  font-size: 12px;
}

.mode,
.back-top {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 50%;
  background: #f5f5f5;
  color: #666;
}

.gallery-single {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.gallery-double {
  display: flex;
  gap: 6px;
  align-items: flex-start;
}

.gallery-column {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
}

.tile {
  display: block;
  width: 100%;
  margin: 0;
  padding: 0;
  border: none;
  border-radius: 4px;
  background: #f2f2f2;
  overflow: hidden;
}

.tile img {
  display: block;
  width: 100%;
  height: auto;
  max-height: 62vh;
  object-fit: cover;
  object-position: top;
}

.gallery-single .tile img {
  max-height: 86vh;
}

.empty {
  padding: 28px 0;
  color: #999;
  font-size: 13px;
  text-align: center;
}

.viewer {
  position: fixed;
  inset: 0;
  z-index: 120;
  display: flex;
  flex-direction: column;
  background: #000;
}

.viewer-stage {
  flex: 1;
  display: block;
  overflow: hidden;
  touch-action: pan-y;
}

.viewer-stage.zoomed {
  touch-action: none;
}

.viewer-track {
  display: flex;
  width: 300%;
  height: 100%;
  will-change: transform;
}

.viewer-slide {
  flex: 0 0 33.3333%;
  display: block;
  height: 100%;
  overflow-x: hidden;
  overflow-y: auto;
  scrollbar-width: none;
  touch-action: pan-y;
}

.viewer-slide-inner {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  min-height: 100%;
}

.viewer-slide::-webkit-scrollbar {
  display: none;
}

.viewer-slide-inner img {
  display: block;
  flex: 0 0 auto;
  width: 100%;
  height: auto;
  max-width: none;
  max-height: none;
  transition: transform 0.05s linear;
  user-select: none;
}

.viewer-info {
  flex: 0 0 auto;
  padding: calc(10px + env(safe-area-inset-top)) 12px 10px;
  background: #000;
  color: #fff;
}

.viewer-title {
  overflow: hidden;
  font-size: 14px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.viewer-line {
  margin-top: 3px;
  color: #bbb;
  font-size: 12px;
}

.viewer-stage {
  min-height: 0;
}

.viewer-actions {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 12px calc(10px + env(safe-area-inset-bottom));
  background: #000;
}

.viewer-actions button {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 34px;
  padding: 7px 10px;
  border: 1px solid rgb(255 255 255 / 24%);
  border-radius: 8px;
  background: rgb(255 255 255 / 8%);
  color: #fff;
  font-size: 12px;
}

.viewer-actions .danger {
  flex: 0 0 38px;
}


.viewer-crop {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 0;
  padding: 0 20px;
  overflow: hidden;
  background: #000;
}

.crop-frame {
  position: relative;
  display: inline-block;
  max-width: calc(100vw - 40px);
  max-height: calc(100dvh - 64px);
  line-height: 0;
}

.crop-frame img {
  display: block;
  width: auto;
  height: auto;
  max-width: calc(100vw - 40px);
  max-height: calc(100dvh - 64px);
  user-select: none;
}

.crop-box {
  position: absolute;
  box-sizing: border-box;
  border: 1px solid #fff;
  box-shadow: 0 0 0 9999px rgb(0 0 0 / 55%);
  touch-action: none;
}

.crop-grid-v1,
.crop-grid-v2,
.crop-grid-h1,
.crop-grid-h2 {
  position: absolute;
  background: rgb(255 255 255 / 35%);
}

.crop-grid-v1,
.crop-grid-v2 {
  top: 0;
  bottom: 0;
  width: 1px;
}

.crop-grid-v1 {
  left: 33.333%;
}

.crop-grid-v2 {
  left: 66.666%;
}

.crop-grid-h1,
.crop-grid-h2 {
  left: 0;
  right: 0;
  height: 1px;
}

.crop-grid-h1 {
  top: 33.333%;
}

.crop-grid-h2 {
  top: 66.666%;
}

.crop-handle {
  position: absolute;
  width: 26px;
  height: 26px;
  margin: -13px;
}

.crop-handle::after {
  content: '';
  position: absolute;
  inset: 8px;
  border-radius: 50%;
  background: #fff;
  box-shadow: 0 1px 4px rgb(0 0 0 / 45%);
}

.crop-handle.nw { top: 0; left: 0; }
.crop-handle.n { top: 0; left: 50%; }
.crop-handle.ne { top: 0; left: 100%; }
.crop-handle.e { top: 50%; left: 100%; }
.crop-handle.se { top: 100%; left: 100%; }
.crop-handle.s { top: 100%; left: 50%; }
.crop-handle.sw { top: 100%; left: 0; }
.crop-handle.w { top: 50%; left: 0; }

.viewer-actions .primary {
  border-color: #ff7a00;
  background: #ff7a00;
  color: #fff;
}
.viewer-actions .close {
  flex: 0 0 38px;
  min-height: 34px;
}
</style>
