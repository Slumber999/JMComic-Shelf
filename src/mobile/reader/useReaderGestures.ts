import { computed, ref, onBeforeUnmount, type Ref } from 'vue'
import { longPressSave } from '../useLongPressSave.ts'

export type ReadingMode = 'paged' | 'scroll'

interface GestureOptions {
  scrollContainer: Ref<HTMLElement | undefined>
  readingMode: Readonly<Ref<ReadingMode>>
  pageCount: Readonly<Ref<number>>
  pageIndex: Readonly<Ref<number>>
  loadingChapter: Readonly<Ref<boolean>>
  prevPage: () => void
  nextPage: () => void
  toggleBar: () => void
}

// ---------- 手势：双指缩放 / 放大后平移 > swipe 翻页 > 单击切控件 ----------

const SWIPE_THRESHOLD = 50
const DIRECTION_THRESHOLD = 8
const TAP_MAX_MOVE = 10
const TAP_MAX_MS = 280
const EDGE_RATIO = 0.15
/// 放大后拖到图片边界再拖出这么多像素，才触发翻页
const EDGE_FLIP_PX = 56
const MAX_ZOOM = 4

interface PointerGesture {
  id: number
  startX: number
  startY: number
  startedAt: number
  axis?: 'x' | 'y'
}

export function useReaderGestures(options: GestureOptions) {
  const { scrollContainer, readingMode, pageCount, pageIndex, loadingChapter, prevPage, nextPage, toggleBar } = options
  let gesture: PointerGesture | undefined

  // ---------- 放大：只缩放漫画图，控制栏保持原样 ----------

  const pagedImage = ref<HTMLImageElement>()
  const scrollLayer = ref<HTMLElement>()
  /// 条漫整条缩放：只对内容层做 transform，滚动位置不动；锚点换算后跟手
  const scrollScale = ref(1)
  const scrollTx = ref(0)
  const scrollTy = ref(0)
  const scrollZoomStyle = computed(() =>
    scrollScale.value === 1
      ? undefined
      : { transform: `translate3d(${scrollTx.value}px, ${scrollTy.value}px, 0) scale(${scrollScale.value})` },
  )
  /// 手指中点下的内容坐标（未缩放）
  let scrollAnchor = { x: 0, y: 0 }
  let scrollPinch: { dist: number; scale: number } | undefined
  let scrollPan: { x: number; y: number; tx: number; ty: number } | undefined

  /// 把当前 transform 折算回滚动位置：缩回 1× 时画面停在该处，不回到起点
  function absorbScrollZoom(midY: number) {
    const container = scrollContainer.value
    if (container === undefined || scrollScale.value === 1) {
      return
    }
    const contentY = (midY + container.scrollTop - scrollTy.value) / scrollScale.value
    scrollScale.value = 1
    scrollTx.value = 0
    scrollTy.value = 0
    container.scrollLeft = 0
    container.scrollTop = contentY - midY
  }

  function resetScrollZoom(absorb = false) {
    const container = scrollContainer.value
    if (absorb && container !== undefined) {
      absorbScrollZoom(container.clientHeight / 2)
    }
    scrollScale.value = 1
    scrollTx.value = 0
    scrollTy.value = 0
    scrollPinch = undefined
    scrollPan = undefined
    if (container !== undefined) {
      container.style.touchAction = ''
    }
  }

  function clampScrollZoom() {
    const container = scrollContainer.value
    const layer = scrollLayer.value
    if (container === undefined || layer === undefined) {
      return
    }
    const s = scrollScale.value
    scrollTx.value = Math.min(
      container.scrollLeft,
      Math.max(container.scrollLeft + container.clientWidth - s * layer.clientWidth, scrollTx.value),
    )
    scrollTy.value = Math.min(
      container.scrollTop,
      Math.max(container.scrollTop + container.clientHeight - s * layer.clientHeight, scrollTy.value),
    )
  }

  function startScrollZoom(midX: number, midY: number, dist: number) {
    const container = scrollContainer.value
    if (container === undefined) {
      return
    }
    container.style.touchAction = 'none'
    const s = scrollScale.value
    scrollAnchor = {
      x: (midX + container.scrollLeft - scrollTx.value) / s,
      y: (midY + container.scrollTop - scrollTy.value) / s,
    }
    scrollPinch = { dist, scale: s }
  }

  function applyScrollZoom(next: number, midX: number, midY: number, dist: number) {
    const container = scrollContainer.value
    if (container === undefined) {
      return
    }
    const clamped = Math.min(MAX_ZOOM, Math.max(1, next))
    if (clamped === 1) {
      // 缩到最小后重新起手：不松指也能立刻再放大
      absorbScrollZoom(midY)
      scrollAnchor = { x: midX, y: midY + container.scrollTop }
      scrollPinch = { dist, scale: 1 }
      return
    }
    scrollScale.value = clamped
    scrollTx.value = midX + container.scrollLeft - clamped * scrollAnchor.x
    scrollTy.value = midY + container.scrollTop - clamped * scrollAnchor.y
    clampScrollZoom()
  }

  const zoomScale = ref(1)
  const zoomTx = ref(0)
  const zoomTy = ref(0)
  /// 当前按下的触点：两指距离用来算缩放倍率
  const pointers = new Map<number, { x: number; y: number }>()
  let pinchStart: { dist: number; scale: number } | undefined
  let panStart:
    | { x: number; y: number; tx: number; ty: number; edgeX: number; at: number }
    | undefined

  function zoomTransform() {
    return `translate3d(${zoomTx.value}px, ${zoomTy.value}px, 0) scale(${zoomScale.value})`
  }

  const zoomStyle = computed(() => (zoomScale.value === 1 ? undefined : { transform: zoomTransform() }))

  function beginPan(event: PointerEvent) {
    panStart = {
      x: event.clientX,
      y: event.clientY,
      tx: zoomTx.value,
      ty: zoomTy.value,
      edgeX: 0,
      at: Date.now(),
    }
  }

  function resetZoom() {
    resetScrollZoom()
    zoomScale.value = 1
    zoomTx.value = 0
    zoomTy.value = 0
    pinchStart = undefined
    panStart = undefined
  }

  /// 平移限制在图片内，超出部分用来判断「拖到边界后翻页」
  function clampPan(tx: number, ty: number) {
    const container = scrollContainer.value
    const scale = zoomScale.value
    if (container === undefined) {
      return { tx, ty, edgeX: 0 }
    }
    if (readingMode.value === 'paged') {
      const image = pagedImage.value
      if (image === undefined) {
        return { tx, ty, edgeX: 0 }
      }
      const maxX = Math.max(0, (image.clientWidth * scale - container.clientWidth) / 2)
      const maxY = Math.max(0, (image.clientHeight * scale - container.clientHeight) / 2)
      const nextX = Math.min(maxX, Math.max(-maxX, tx))
      const nextY = Math.min(maxY, Math.max(-maxY, ty))
      return { tx: nextX, ty: nextY, edgeX: tx - nextX }
    }
    return { tx, ty, edgeX: 0 }
  }

  function onPointerDown(event: PointerEvent) {
    if (event.pointerType === 'mouse' && event.button !== 0) {
      return
    }
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY })
    if (pointers.size === 1) {
      startLongPress(event.clientX, event.clientY)
    } else {
      cancelLongPress()
    }

    // 两指：进入缩放，翻页手势作废
    if (pointers.size === 2) {
      gesture = undefined
      const [first, second] = [...pointers.values()]
      const dist = Math.hypot(first.x - second.x, first.y - second.y)
      if (readingMode.value === 'scroll') {
        startScrollZoom((first.x + second.x) / 2, (first.y + second.y) / 2, dist)
      } else {
        pinchStart = { dist, scale: zoomScale.value }
      }
      panStart = undefined
      return
    }
    if (pointers.size > 2) {
      return
    }

    // 放大后的单指：翻页模式拖图片，条漫模式拖当前页
    if (readingMode.value === 'scroll' && scrollScale.value > 1) {
      gesture = undefined
      scrollPan = { x: event.clientX, y: event.clientY, tx: scrollTx.value, ty: scrollTy.value }
      return
    }
    if (zoomScale.value > 1) {
      gesture = undefined
      beginPan(event)
      return
    }

    // 第二根手指按下（缩放）不参与翻页/单击判定
    if (gesture !== undefined) {
      gesture = undefined
      return
    }
    gesture = {
      id: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      startedAt: Date.now(),
    }
  }

  function onPointerMove(event: PointerEvent) {
    if (pointers.has(event.pointerId)) {
      pointers.set(event.pointerId, { x: event.clientX, y: event.clientY })
    }
    if (
      longPressTimer !== 0 &&
      (pointers.size > 1 ||
        Math.hypot(event.clientX - longPressOrigin.x, event.clientY - longPressOrigin.y) >
          TAP_MAX_MOVE)
    ) {
      cancelLongPress()
    }

    // 条漫：整条按两指距离缩放，锚点跟随中点
    if (readingMode.value === 'scroll' && scrollPinch !== undefined && pointers.size >= 2) {
      const [first, second] = [...pointers.values()]
      const dist = Math.hypot(first.x - second.x, first.y - second.y)
      if (scrollPinch.dist > 0) {
        applyScrollZoom(
          (dist / scrollPinch.dist) * scrollPinch.scale,
          (first.x + second.x) / 2,
          (first.y + second.y) / 2,
          dist,
        )
      }
      return
    }

    // 翻页：按两指距离缩放图片
    if (pinchStart !== undefined && pointers.size >= 2) {
      const [first, second] = [...pointers.values()]
      const dist = Math.hypot(first.x - second.x, first.y - second.y)
      if (pinchStart.dist > 0) {
        const next = Math.min(MAX_ZOOM, Math.max(1, (dist / pinchStart.dist) * pinchStart.scale))
        if (readingMode.value === 'paged') {
          zoomScale.value = next
          if (next === 1) {
            zoomTx.value = 0
            zoomTy.value = 0
          } else {
            const clamped = clampPan(zoomTx.value, zoomTy.value)
            zoomTx.value = clamped.tx
            zoomTy.value = clamped.ty
          }
        }
      }
      return
    }

    // 双指抬掉一根后继续平移，不打断
    if (pinchStart === undefined && panStart === undefined && pointers.size === 1 && zoomScale.value > 1) {
      beginPan(event)
    }

    if (scrollPan !== undefined) {
      scrollTx.value = scrollPan.tx + (event.clientX - scrollPan.x)
      scrollTy.value = scrollPan.ty + (event.clientY - scrollPan.y)
      clampScrollZoom()
      return
    }
    if (panStart !== undefined) {
      const clamped = clampPan(
        panStart.tx + (event.clientX - panStart.x),
        panStart.ty + (event.clientY - panStart.y),
      )
      zoomTx.value = clamped.tx
      zoomTy.value = clamped.ty
      panStart.edgeX = clamped.edgeX
      return
    }

    const current = gesture
    if (current === undefined || current.id !== event.pointerId || current.axis !== undefined) {
      return
    }
    const dx = event.clientX - current.startX
    const dy = event.clientY - current.startY
    if (Math.hypot(dx, dy) < DIRECTION_THRESHOLD) {
      return
    }
    // 先定方向：横向手势才可能翻页，纵向交给浏览器滚动
    current.axis = Math.abs(dx) >= Math.abs(dy) ? 'x' : 'y'
  }

  function onPointerUp(event: PointerEvent) {
    cancelLongPress()
    pointers.delete(event.pointerId)
    // 长按后忽略抬起
    if (longPressFired) {
      longPressFired = false
      return
    }
    if (pointers.size < 2) {
      pinchStart = undefined
      scrollPinch = undefined
    }
    scrollPan = undefined
    if (scrollScale.value <= 1.02) {
      resetScrollZoom(true)
    }

    const pan = panStart
    if (pan !== undefined) {
      panStart = undefined
      const moved = Math.hypot(event.clientX - pan.x, event.clientY - pan.y)
      // 放大时轻点仍然切换控件显隐
      if (moved < TAP_MAX_MOVE && Date.now() - pan.at < TAP_MAX_MS) {
        handleTap(event)
        return
      }
      // 只有左右翻页模式才有「拖到边界继续拖就翻页」；条漫模式不翻页
      if (readingMode.value === 'paged' && Math.abs(pan.edgeX) >= EDGE_FLIP_PX) {
        const goPrev = pan.edgeX > 0
        resetZoom()
        if (goPrev) {
          prevPage()
        } else {
          nextPage()
        }
      }
      return
    }

    const current = gesture
    if (current === undefined || current.id !== event.pointerId) {
      return
    }
    gesture = undefined

    const dx = event.clientX - current.startX
    const dy = event.clientY - current.startY
    const distance = Math.hypot(dx, dy)
    const duration = Date.now() - current.startedAt

    // swipe：翻页模式 1x 时生效，放大后横向拖动用来平移图片
    if (
      readingMode.value === 'paged' &&
      current.axis === 'x' &&
      Math.abs(dx) >= SWIPE_THRESHOLD &&
      Math.abs(dx) > Math.abs(dy) * 1.2
    ) {
      if (dx < 0) {
        nextPage()
      } else {
        prevPage()
      }
      return
    }

    if (distance > TAP_MAX_MOVE || duration > TAP_MAX_MS) {
      return
    }
    handleTap(event)
  }

  function onPointerCancel(event: PointerEvent) {
    cancelLongPress()
    pointers.delete(event.pointerId)
    if (pointers.size < 2) {
      pinchStart = undefined
      scrollPinch = undefined
    }
    if (pointers.size === 0) {
      panStart = undefined
      scrollPan = undefined
    }
    if (scrollScale.value <= 1.02) {
      resetScrollZoom(true)
    }
    if (gesture?.id === event.pointerId) {
      gesture = undefined
    }
  }

  // ---------- 长按保存当前页到系统相册 ----------

  const LONG_PRESS_MS = 600
  const saveSheetShowing = ref(false)
  const savePage = ref(0)
  let longPressTimer = 0
  let longPressFired = false
  const longPressOrigin = { x: 0, y: 0 }

  function cancelLongPress() {
    if (longPressTimer !== 0) {
      window.clearTimeout(longPressTimer)
      longPressTimer = 0
    }
  }

  function startLongPress(x: number, y: number) {
    cancelLongPress()
    longPressFired = false
    if (!longPressSave.value || pageCount.value === 0 || loadingChapter.value) {
      return
    }
    longPressOrigin.x = x
    longPressOrigin.y = y
    longPressTimer = window.setTimeout(() => {
      longPressTimer = 0
      longPressFired = true
      savePage.value = pageIndex.value
      saveSheetShowing.value = true
    }, LONG_PRESS_MS)
  }

  /// 长按保存入口
  function onPageContextMenu(event: MouseEvent) {
    event.preventDefault()
    if (!longPressSave.value || pageCount.value === 0 || loadingChapter.value) {
      return
    }
    savePage.value = pageIndex.value
    saveSheetShowing.value = true
  }

  /// 单击立即处理
  function handleTap(event: PointerEvent) {
    onSingleTap(event.clientX)
  }

  function onSingleTap(clientX: number) {
    const container = scrollContainer.value
    // 放大时仅切换控件
    if (zoomScale.value > 1) {
      toggleBar()
      return
    }
    // 翻页模式只把左右边缘 15% 留给翻页，中间区域留给显隐控件
    if (
      container !== undefined &&
      readingMode.value === 'paged' &&
      pageCount.value > 0
    ) {
      const rect = container.getBoundingClientRect()
      const ratio = (clientX - rect.left) / rect.width
      if (ratio < EDGE_RATIO) {
        prevPage()
        return
      }
      if (ratio > 1 - EDGE_RATIO) {
        nextPage()
        return
      }
    }
    toggleBar()
  }

  onBeforeUnmount(cancelLongPress)
  return {
    pagedImage, scrollLayer, zoomStyle, zoomScale, scrollZoomStyle, scrollScale, scrollTy,
    saveSheetShowing, savePage, resetZoom, onPageContextMenu,
    onPointerDown, onPointerMove, onPointerUp, onPointerCancel,
  }
}
