<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { PhArrowUp, PhBooks, PhCrop, PhSquaresFour, PhTrash } from '@phosphor-icons/vue'
import { useDialog, useMessage } from 'naive-ui'
import { commands, type GalleryItem } from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { PROTOCOL_BASE } from '../../reader/protocol.ts'
import { useOverlayLayer } from '../useNavStack.ts'
import { useGalleryViewer } from './useGalleryViewer.ts'
import { aspect, cropPixels, galleryColumns } from '../galleryLayout.ts'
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
const { host, scrollToTop } = useScreenScroll()

const items = ref<GalleryItem[]>([])
const loading = ref(false)

const failed = ref(false)
const gallery = ref<HTMLElement>()
const galleryWidth = ref(window.innerWidth - 16)
const viewportHeight = ref(window.innerHeight)
const doubleColumns = computed(() => galleryColumns(items.value, galleryWidth.value, viewportHeight.value))
const observer = new ResizeObserver(([entry]) => {
  if (entry.contentRect.width) galleryWidth.value = entry.contentRect.width
})
function resize() {
  viewportHeight.value = window.innerHeight
}

// 只在切换布局时测量，避免滚动过程中遍历整份画廊。
function captureAnchor() {
  const screen = host?.value?.getBoundingClientRect()
  if (!screen || !gallery.value) return
  const center = screen.top + screen.height / 2
  let best: { id: string; fraction: number; distance: number } | undefined
  // 每一列按纵向位置有序，只需检查中线两侧的图片。
  for (const column of Array.from(gallery.value.querySelectorAll('.gallery-column'))) {
    const tiles = column.children
    let low = 0
    let high = tiles.length
    while (low < high) {
      const mid = Math.floor((low + high) / 2)
      if (tiles[mid].getBoundingClientRect().bottom < center) low = mid + 1
      else high = mid
    }
    for (const tile of [tiles[low], tiles[low - 1]]) {
      if (!(tile instanceof HTMLElement)) continue
      const r = tile.getBoundingClientRect()
      if (!r.height || r.bottom <= screen.top || r.top >= screen.bottom) continue
      const fraction = Math.min(1, Math.max(0, (center - r.top) / r.height))
      const distance = Math.abs(r.top + r.height * fraction - center)
      if (!best || distance < best.distance) {
        best = { id: tile.dataset.id!, fraction, distance }
      }
    }
  }
  return best
}

function locate(id: string, fraction?: number) {
  const scroller = host?.value
  const tile = gallery.value?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)
  if (!scroller || !tile) return
  const screen = scroller.getBoundingClientRect()
  const r = tile.getBoundingClientRect()
  if (fraction === undefined && r.top >= screen.top + 44 && r.bottom <= screen.bottom) return
  const y = r.top + r.height * (fraction ?? 0.5)
  scroller.scrollTop += y - screen.top - screen.height / 2
}

const mode = ref<GalleryMode>(readMode())
const selected = ref<GalleryItem>()
/// 必须是可写 ref：useOverlayLayer 关闭时会写 false，computed 写不进去，返回键就失效
const viewerShowing = ref(false)
useOverlayLayer(viewerShowing)
const {
  stageEl,
  immersive,
  scale,
  slides,
  trackStyle,
  resetViewer,
  settle,
  onTouchStart,
  onTouchMove,
  onTouchEnd,
  cancelTouch,
  onClick,
} = useGalleryViewer(items, selected)
let openedId = ''
let reposition = false
watch(viewerShowing, (showing) => {
  if (showing) return
  settle()
  const id = selected.value?.id
  resetViewer()
  cancelCrop()
  selected.value = undefined
  if (id && (id !== openedId || reposition)) void nextTick(() => locate(id))
})

const modeOrder: GalleryMode[] = ['single', 'double']
const modeLabel = computed(() =>
  mode.value === 'single' ? t('mobile.galleryModeSingle') : t('mobile.galleryModeDouble'),
)

function toggleMode() {
  const anchor = captureAnchor()
  const index = modeOrder.indexOf(mode.value)
  mode.value = modeOrder[(index + 1) % modeOrder.length]
  if (anchor) void nextTick(() => locate(anchor.id, anchor.fraction))
  try {
    localStorage.setItem(MODE_KEY, mode.value)
  } catch {
    // 忽略写入失败
  }
}

async function load() {
  loading.value = true
  failed.value = false
  try {
    const result = await commands.galleryList()
    if (result.status === 'error') {
      showError(result.error)
      failed.value = true
      return
    }
    items.value = result.data
  } catch (error) {
    console.error(error)
    failed.value = true
    showError({ err_title: t('mobile.galleryLoadFailed'), message: String(error), code: 'unknown' })
  } finally {
    loading.value = false
  }
}

function imageUrl(item: GalleryItem): string {
  return `${PROTOCOL_BASE}/gallery/${item.id}?v=${item.updatedAt ?? 0}`
}

function openViewer(item: GalleryItem) {
  resetViewer()
  openedId = item.id
  reposition = false
  selected.value = item
  viewerShowing.value = true
}

function closeViewer() {
  viewerShowing.value = false
}

function jumpToComic() {
  settle()
  const item = selected.value
  if (item === undefined) return
  closeViewer()
  emit('navigate', 'detail', { comicId: item.comicId, title: item.comicTitle })
}

function removeItem() {
  settle()
  const item = selected.value
  if (item === undefined) return
  dialog.warning({
    title: t('mobile.galleryDelete'),
    content: t('mobile.galleryDeleteConfirm'),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: async () => {
      try {
        const result = await commands.galleryRemove(item.id)
        if (result.status === 'error') {
          showError(result.error)
          return
        }
        const removedIndex = items.value.findIndex((entry) => entry.id === item.id)
        items.value = items.value.filter((entry) => entry.id !== item.id)
        if (items.value.length === 0) {
          closeViewer()
          return
        }
        // 删除后接替原位置：优先下一张，没有就上一张
        const nextIndex = Math.min(Math.max(removedIndex, 0), items.value.length - 1)
        if (selected.value?.id !== item.id) return
        selected.value = items.value[nextIndex]
        reposition = true
        resetViewer()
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

const saving = ref(false)
async function saveToAlbum() {
  if (saving.value) return
  settle()
  const item = selected.value
  if (item === undefined) return
  const bridge = galleryBridge()
  if (bridge?.saveImage === undefined) {
    message.warning(t('mobile.saveUnsupported'))
    return
  }
  try {
    saving.value = true
    const response = await fetch(imageUrl(item))
    if (!response.ok) throw new Error(String(response.status))
    const blob = await response.blob()
    if (!blob.size || (blob.type && !blob.type.startsWith('image/'))) throw new Error('无效图片')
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
  } finally {
    saving.value = false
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

const cropping = ref(false)
const frameSize = ref({ width: 0, height: 0 })
const pixels = computed(() => selected.value && cropPixels(cropRect.value, frameSize.value, selected.value))
let cropDrag:
  | {
      pointerId: number
      handle: string
      startX: number
      startY: number
      left: number
      top: number
      width: number
      height: number
    }
  | undefined

const cropBoxStyle = computed(() => ({
  left: `${cropRect.value.left}px`,
  top: `${cropRect.value.top}px`,
  width: `${cropRect.value.width}px`,
  height: `${cropRect.value.height}px`,
}))

function startCrop() {
  settle()
  resetViewer()
  cropMode.value = true
}

function cancelCrop() {
  cropMode.value = false
  endCropDrag()
}

watch(
  cropMode,
  () => {
    endCropDrag()
    frameSize.value = { width: 0, height: 0 }
    resetCrop()
  },
  { flush: 'sync' },
)

function resetCrop() {
  cropRect.value = { left: 0, top: 0, ...frameSize.value }
}

watch(cropFrameEl, (frame, _, cleanup) => {
  if (!frame) return
  const measure = new ResizeObserver(() => {
    if (!frame.clientWidth || !frame.clientHeight) return
    const { width, height } = frameSize.value
    frameSize.value = { width: frame.clientWidth, height: frame.clientHeight }
    if (!width || !height) return resetCrop()
    endCropDrag()
    const r = cropRect.value
    const sx = frame.clientWidth / width
    const sy = frame.clientHeight / height
    cropRect.value = { left: r.left * sx, top: r.top * sy, width: r.width * sx, height: r.height * sy }
  })
  measure.observe(frame)
  cleanup(() => measure.disconnect())
})

function beginCropDrag(event: PointerEvent, handle: string) {
  if (cropSaving.value || cropDrag || event.button !== 0) return
  event.preventDefault()
  const target = event.currentTarget
  if (target instanceof HTMLElement && event.isTrusted) target.setPointerCapture(event.pointerId)
  cropping.value = true
  const rect = cropRect.value
  cropDrag = {
    pointerId: event.pointerId,
    handle,
    startX: event.clientX,
    startY: event.clientY,
    left: rect.left,
    top: rect.top,
    width: rect.width,
    height: rect.height,
  }
  window.addEventListener('pointermove', onCropDrag)
  window.addEventListener('pointerup', endCropDrag)
  window.addEventListener('pointercancel', endCropDrag)
}

function onCropDrag(event: PointerEvent) {
  const drag = cropDrag
  const frame = cropFrameEl.value
  if (!drag || !frame || event.pointerId !== drag.pointerId) return
  const maxWidth = frame.clientWidth
  const maxHeight = frame.clientHeight
  // 旋转屏幕后，已有选框可能小于常规触控下限，继续拖动时不能跳出图片。
  const minWidth = Math.min(40, drag.width)
  const minHeight = Math.min(40, drag.height)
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
    if (drag.handle.includes('w')) left = Math.min(Math.max(0, drag.left + dx), right - minWidth)
    if (drag.handle.includes('e')) right = Math.max(Math.min(maxWidth, right + dx), left + minWidth)
    if (drag.handle.includes('n')) top = Math.min(Math.max(0, drag.top + dy), bottom - minHeight)
    if (drag.handle.includes('s')) bottom = Math.max(Math.min(maxHeight, bottom + dy), top + minHeight)
  }
  cropRect.value = { left, top, width: right - left, height: bottom - top }
}

function endCropDrag(event?: PointerEvent) {
  if (event && cropDrag?.pointerId !== event.pointerId) return
  cropping.value = false
  window.removeEventListener('pointerup', endCropDrag)
  window.removeEventListener('pointercancel', endCropDrag)
  cropDrag = undefined
  window.removeEventListener('pointermove', onCropDrag)
}

async function confirmCrop() {
  const item = selected.value
  if (!item || !pixels.value || cropSaving.value) return
  const { x, y, width, height } = pixels.value
  endCropDrag()
  cropSaving.value = true
  try {
    const result = await commands.galleryCrop(item.id, x, y, width, height)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    items.value = items.value.map((entry) => (entry.id === result.data.id ? result.data : entry))
    if (selected.value?.id === item.id) {
      selected.value = result.data
      reposition = true
      cropMode.value = false
      resetViewer()
    }
    message.success(t('mobile.galleryCropDone'))
  } catch (error) {
    console.error(error)
    message.error(t('mobile.galleryCropFailed'))
  } finally {
    cropSaving.value = false
  }
}

onMounted(() => {
  if (gallery.value) observer.observe(gallery.value)
  window.addEventListener('resize', resize)
  void load()
})
onBeforeUnmount(() => {
  observer.disconnect()
  window.removeEventListener('resize', resize)
  endCropDrag()
})
</script>

<template>
  <section ref="gallery" class="gallery">
    <div class="meta-row">
      <span class="count">{{ t('mobile.galleryCount', { count: items.length }) }}</span>
      <div class="meta-actions">
        <button class="mode" type="button" :aria-label="modeLabel" :title="modeLabel" @click="toggleMode">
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
    <div v-else-if="failed" class="empty">
      {{ t('mobile.galleryLoadFailed') }}
      <button type="button" @click="load">{{ t('common.retry') }}</button>
    </div>
    <div v-else-if="items.length === 0" class="empty">{{ t('mobile.galleryEmpty') }}</div>
    <div v-else :class="mode === 'single' ? 'gallery-single' : 'gallery-double'">
      <div
        v-for="(column, columnIndex) in mode === 'single' ? [items] : doubleColumns"
        :key="columnIndex"
        class="gallery-column">
        <button
          v-for="item in column"
          :key="item.id"
          :data-id="item.id"
          :aria-label="item.comicTitle || 'JM' + item.comicId"
          :style="{ aspectRatio: String(aspect(item)) }"
          class="tile"
          type="button"
          @click="openViewer(item)">
          <img :src="imageUrl(item)" alt="" loading="lazy" decoding="async" />
        </button>
      </div>
    </div>

    <teleport to="body">
      <div v-if="viewerShowing && selected !== undefined" class="viewer" @click.self="!cropMode && closeViewer()">
        <div v-if="!cropMode && !immersive" class="viewer-info">
          <div class="viewer-title">{{ selected.comicTitle || `JM${selected.comicId}` }}</div>
          <div class="viewer-line">
            JM{{ selected.comicId }}
            <span v-if="selected.chapterTitle !== ''">· {{ selected.chapterTitle }}</span>
            · {{ t('mobile.galleryPage', { page: selected.pageIndex + 1 }) }}
          </div>
        </div>
        <div v-if="cropMode" class="viewer-crop">
          <div v-if="cropping && pixels" class="crop-size">{{ pixels.width }} × {{ pixels.height }}</div>
          <div ref="cropFrameEl" class="crop-frame">
            <img :src="imageUrl(selected)" alt="" draggable="false" />
            <div
              v-if="cropRect.width > 0"
              class="crop-box"
              :class="{ adjusting: cropping }"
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
          @touchend="onTouchEnd"
          @touchcancel="cancelTouch"
          @click="onClick">
          <div class="viewer-track" :style="trackStyle">
            <div v-for="(item, position) in slides" :key="position" class="viewer-slide">
              <div
                v-if="item !== undefined"
                class="viewer-slide-inner"
                :style="{ width: (position === 1 ? scale : 1) * 100 + '%' }">
                <img :src="imageUrl(item)" alt="" :style="{ aspectRatio: String(aspect(item)) }" draggable="false" />
              </div>
            </div>
          </div>
        </div>
        <div v-if="cropMode" class="viewer-actions">
          <button type="button" :disabled="cropSaving" @click="cancelCrop">{{ t('common.cancel') }}</button>
          <button type="button" :disabled="cropSaving" @click="resetCrop">{{ t('mobile.galleryCropReset') }}</button>
          <button class="primary" type="button" :disabled="cropSaving || !pixels" @click="confirmCrop">
            {{ t('mobile.galleryCropConfirm') }}
          </button>
        </div>
        <div v-else-if="!immersive" class="viewer-actions viewer-toolbar">
          <button type="button" @click="jumpToComic">{{ t('mobile.galleryOpenComic') }}</button>
          <button type="button" :disabled="saving" @click="saveToAlbum">{{ t('mobile.gallerySaveAlbum') }}</button>
          <button class="danger" type="button" :aria-label="t('mobile.galleryDelete')" @click="removeItem">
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
  flex: none;
  position: relative;
  max-height: 62vh;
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
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
  object-position: top;
}

.gallery-single .tile {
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

.viewer-stage.zoomed .viewer-slide {
  touch-action: none;
  overflow: hidden;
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
  pointer-events: none;
  user-select: none;
}

/* 浏览时两栏悬浮，显隐不改变图片视口；裁剪工具栏仍参与布局。 */
.viewer-info,
.viewer-toolbar {
  position: absolute;
  inset-inline: 0;
  z-index: 1;
}

.viewer-info {
  top: 0;
  pointer-events: none;
  padding: calc(10px + env(safe-area-inset-top)) 12px 10px;
  background: linear-gradient(to bottom, #000, rgb(0 0 0 / 72%) 75%, transparent);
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

.viewer-toolbar {
  bottom: 0;
  background: linear-gradient(to top, #000, rgb(0 0 0 / 78%) 82%, transparent);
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

.crop-size {
  position: absolute;
  z-index: 1;
  top: calc(8px + env(safe-area-inset-top));
  padding: 6px 12px;
  border-radius: 8px;
  background: rgb(0 0 0 / 65%);
  color: white;
  font-size: 13px;
  pointer-events: none;
}

.viewer-crop {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 0;
  padding: calc(20px + env(safe-area-inset-top)) 20px 20px;
  overflow: hidden;
  background: #000;
}

.crop-frame {
  position: relative;
  display: inline-block;
  max-width: calc(100vw - 40px);
  max-height: calc(100vh - 100px - env(safe-area-inset-top) - env(safe-area-inset-bottom));
  max-height: calc(100dvh - 100px - env(safe-area-inset-top) - env(safe-area-inset-bottom));
  line-height: 0;
}

.crop-frame img {
  display: block;
  width: auto;
  height: auto;
  max-width: calc(100vw - 40px);
  max-height: calc(100vh - 100px - env(safe-area-inset-top) - env(safe-area-inset-bottom));
  max-height: calc(100dvh - 100px - env(safe-area-inset-top) - env(safe-area-inset-bottom));
  user-select: none;
}

.crop-box {
  position: absolute;
  box-sizing: border-box;
  border: 1px solid #fff;
  box-shadow: 0 0 0 9999px rgb(0 0 0 / 55%);
  touch-action: none;
}

.crop-box:not(.adjusting) > span:not(.crop-handle) {
  visibility: hidden;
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
  /* 小选框中相邻热区不重叠，中间仍可拖动。 */
  width: min(38px, 50%);
  height: min(38px, 50%);
  transform: translate(-50%, -50%);
}

.crop-handle::after {
  content: '';
  position: absolute;
  top: 50%;
  left: 50%;
  width: 10px;
  height: 10px;
  transform: translate(-50%, -50%);
  border-radius: 50%;
  background: #fff;
  box-shadow: 0 1px 4px rgb(0 0 0 / 45%);
}

.crop-handle.nw {
  top: 0;
  left: 0;
}
.crop-handle.n {
  top: 0;
  left: 50%;
}
.crop-handle.ne {
  top: 0;
  left: 100%;
}
.crop-handle.e {
  top: 50%;
  left: 100%;
}
.crop-handle.se {
  top: 100%;
  left: 100%;
}
.crop-handle.s {
  top: 100%;
  left: 50%;
}
.crop-handle.sw {
  top: 100%;
  left: 0;
}
.crop-handle.w {
  top: 50%;
  left: 0;
}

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
