import { computed, nextTick, onBeforeUnmount, ref, watch, type Ref } from 'vue'
import type { GalleryItem } from '../../bindings.ts'

type Point = { x: number; y: number }
const point = (touch: Touch) => ({ x: touch.clientX, y: touch.clientY })
const midpoint = ([a, b]: TouchList) => ({ x: (a.clientX + b.clientX) / 2, y: (a.clientY + b.clientY) / 2 })
const distance = ([a, b]: TouchList) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY)

export function useGalleryViewer(items: Ref<GalleryItem[]>, selected: Ref<GalleryItem | undefined>) {
  const stageEl = ref<HTMLElement>()
  const immersive = ref(false)
  const scale = ref(1)
  const dragX = ref(0)
  const animating = ref(false)
  let slideTimer: number | undefined
  let tapTimer: number | undefined
  let pending: GalleryItem | undefined
  let lastTap: Point | undefined
  let start: Point | undefined
  let pan: Point | undefined
  let pinch: { distance: number; scale: number; anchor: Point } | undefined
  let direction: 'x' | 'y' | undefined
  let ignoreClickUntil = 0
  let moved = false
  let session = 0

  const index = computed(() => items.value.findIndex((item) => item.id === selected.value?.id))
  const slides = computed(() =>
    index.value < 0 ? [] : [items.value[index.value - 1], items.value[index.value], items.value[index.value + 1]],
  )
  const trackStyle = computed(() => ({
    transform: `translate3d(calc(-33.333333% + ${dragX.value}px),0,0)`,
    transition: animating.value ? 'transform 200ms ease-out' : 'none',
  }))
  const current = () => stageEl.value?.querySelectorAll<HTMLElement>('.viewer-slide')[1]
  const image = () => current()?.querySelector('img')

  // 缩放以图片中的相对位置为锚点；滚动边界由浏览器处理，长图已经滚过的距离也计入。
  function anchorAt(p: Point) {
    const r = image()?.getBoundingClientRect()
    if (!r?.width || !r.height) return { x: 0.5, y: 0.5 }
    return { x: (p.x - r.left) / r.width, y: (p.y - r.top) / r.height }
  }
  function keepAnchor(anchor: Point, p: Point) {
    const version = session
    void nextTick(() => {
      if (version !== session) return
      const slide = current()
      const r = image()?.getBoundingClientRect()
      if (!slide || !r) return
      slide.scrollBy(r.left + anchor.x * r.width - p.x, r.top + anchor.y * r.height - p.y)
    })
  }

  function cancelTap() {
    clearTimeout(tapTimer)
    lastTap = undefined
  }
  function tap(p: Point) {
    if (lastTap && Math.hypot(lastTap.x - p.x, lastTap.y - p.y) < 36) {
      cancelTap()
      const anchor = anchorAt(p)
      scale.value = scale.value > 1 ? 1 : 2.5
      keepAnchor(anchor, p)
      return
    }
    cancelTap()
    lastTap = p
    tapTimer = window.setTimeout(() => {
      lastTap = undefined
      if (stageEl.value) immersive.value = !immersive.value
    }, 260)
  }
  function onClick(event: MouseEvent) {
    if (performance.now() >= ignoreClickUntil) tap({ x: event.clientX, y: event.clientY })
  }

  function resetScroll() {
    scale.value = 1
    void nextTick(() => current()?.scrollTo(0, 0))
  }
  function settle(commit = true) {
    clearTimeout(slideTimer)
    if (commit && pending) {
      selected.value = pending
      resetScroll()
    }
    pending = undefined
    animating.value = false
    dragX.value = 0
  }
  function cancelTouch() {
    start = pan = pinch = direction = undefined
    cancelTap()
    settle(false)
  }
  function resetViewer() {
    session++
    cancelTouch()
    immersive.value = false
    resetScroll()
  }
  watch(() => selected.value?.id, cancelTap)
  onBeforeUnmount(() => {
    session++
    cancelTouch()
  })

  function begin(p: Point) {
    const slide = current()
    start = p
    direction = undefined
    pan = { x: slide?.scrollLeft ?? 0, y: slide?.scrollTop ?? 0 }
  }
  function onTouchStart(event: TouchEvent) {
    settle()
    const touches = event.touches
    if (touches.length === 2) {
      dragX.value = 0
      cancelTap()
      moved = true
      pinch = { distance: Math.max(1, distance(touches)), scale: scale.value, anchor: anchorAt(midpoint(touches)) }
    } else if (touches.length === 1) {
      if (lastTap) clearTimeout(tapTimer)
      moved = false
      begin(point(touches[0]))
    }
  }
  function onTouchMove(event: TouchEvent) {
    const touches = event.touches
    if (touches.length === 2 && pinch) {
      if (event.cancelable) event.preventDefault()
      scale.value = Math.min(4, Math.max(1, (pinch.scale * distance(touches)) / pinch.distance))
      keepAnchor(pinch.anchor, midpoint(touches))
      return
    }
    if (touches.length !== 1 || !start || !pan) return
    const dx = touches[0].clientX - start.x
    const dy = touches[0].clientY - start.y
    if (!moved && Math.hypot(dx, dy) < 6) return
    moved = true
    cancelTap()
    if (scale.value > 1) {
      if (event.cancelable) event.preventDefault()
      current()?.scrollTo(pan.x - dx, pan.y - dy)
      return
    }
    direction ??= Math.abs(dx) > Math.abs(dy) * 1.2 ? 'x' : 'y'
    if (direction !== 'x') return
    if (event.cancelable) event.preventDefault()
    const width = stageEl.value?.clientWidth ?? window.innerWidth
    dragX.value = Math.max(index.value < items.value.length - 1 ? -width : 0, Math.min(index.value > 0 ? width : 0, dx))
  }
  function onTouchEnd(event: TouchEvent) {
    ignoreClickUntil = performance.now() + 600
    if (event.touches.length >= 2) return
    if (pinch) {
      pinch = undefined
      if (event.touches.length === 1) {
        begin(point(event.touches[0]))
        direction = 'y'
        return
      }
    }
    if (!moved && start) tap(start)
    else if (dragX.value) {
      const width = stageEl.value?.clientWidth ?? window.innerWidth
      const delta = -Math.sign(dragX.value)
      if (Math.abs(dragX.value) > width * 0.12) pending = items.value[index.value + delta]
      animating.value = true
      dragX.value = pending ? -delta * width : 0
      slideTimer = window.setTimeout(settle, 200)
    }
    start = pan = direction = undefined
  }

  return {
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
  }
}
