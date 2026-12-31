<script setup lang="ts">
import { ref, watch } from 'vue'

const props = defineProps<{ container: HTMLElement }>()
const rail = ref<HTMLElement>()
const thumb = ref<HTMLElement>()
const visible = ref(false)
const hovering = ref(false)
const drag = ref<{ id: number; grip: number }>()
let timer: number | undefined
let frame = 0

function fadeLater() {
  window.clearTimeout(timer)
  if (!drag.value && !hovering.value) {
    timer = window.setTimeout(() => { visible.value = false }, 900)
  }
}

function geometry() {
  const { clientHeight, scrollHeight, scrollTop } = props.container
  const range = scrollHeight - clientHeight
  const height = Math.max(44, clientHeight ** 2 / scrollHeight)
  const travel = clientHeight - height
  if (range <= 0 || travel <= 0) return
  return { range, height, travel, top: travel * Math.max(0, Math.min(1, scrollTop / range)) }
}

function update() {
  frame = 0
  const bounds = geometry()
  if (!thumb.value || !bounds) {
    visible.value = false
    return
  }
  thumb.value.style.height = bounds.height + 'px'
  thumb.value.style.transform = 'translateY(' + bounds.top + 'px)'
  visible.value = true
  fadeLater()
}

function onScroll() {
  if (!frame) frame = requestAnimationFrame(update)
}

function enter() {
  hovering.value = true
  onScroll()
}

function leave() {
  hovering.value = false
  fadeLater()
}

// 按住滑块时保留抓取点，点击轨道时以滑块中心定位。
function start(event: PointerEvent) {
  if (!rail.value || event.button !== 0 || drag.value) return
  const bounds = geometry()
  if (!bounds) return
  event.preventDefault()
  const offset = event.clientY - rail.value.getBoundingClientRect().top - bounds.top
  const onThumb = offset >= 0 && offset <= bounds.height
  drag.value = { id: event.pointerId, grip: onThumb ? offset / bounds.height : 0.5 }
  rail.value.setPointerCapture(event.pointerId)
  window.clearTimeout(timer)
  if (!onThumb) move(event)
}

function move(event: PointerEvent) {
  if (!rail.value || drag.value?.id !== event.pointerId) return
  const bounds = geometry()
  if (!bounds) return
  // 懒加载会改变内容总高度，始终用当前轨道和指针的绝对位置计算。
  const top = event.clientY - rail.value.getBoundingClientRect().top - drag.value.grip * bounds.height
  const el = props.container
  el.scrollTop = Math.min(1, Math.max(0, top / bounds.travel)) * bounds.range
  onScroll()
}

function stop(event: PointerEvent) {
  if (drag.value?.id !== event.pointerId) return
  drag.value = undefined
  const rect = rail.value?.getBoundingClientRect()
  hovering.value = !!rect && event.clientX >= rect.left && event.clientX < rect.right &&
    event.clientY >= rect.top && event.clientY < rect.bottom
  fadeLater()
}

function wheel(event: WheelEvent) {
  if (event.ctrlKey) return
  event.preventDefault()
  const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? props.container.clientHeight : 1
  props.container.scrollBy({ top: event.deltaY * unit })
}

watch(() => props.container, (el, _, cleanup) => {
  el.addEventListener('scroll', onScroll, { passive: true })
  const observer = new ResizeObserver(() => {
    if (visible.value || hovering.value) onScroll()
  })
  observer.observe(el)
  cleanup(() => {
    el.removeEventListener('scroll', onScroll)
    observer.disconnect()
    cancelAnimationFrame(frame)
    frame = 0
    window.clearTimeout(timer)
    visible.value = hovering.value = false
    drag.value = undefined
  })
}, { immediate: true })
</script>

<template>
  <div
    ref="rail"
    class="reader-rail"
    :class="{ visible, expanded: hovering || drag, dragging: drag }"
    aria-hidden="true"
    @pointerenter="enter"
    @pointerleave="leave"
    @pointerdown="start"
    @pointermove="move"
    @lostpointercapture="stop"
    @wheel="wheel">
    <div ref="thumb" class="reader-thumb" />
  </div>
</template>

<style scoped>
.reader-rail {
  position: absolute;
  inset: 0 0 0 auto;
  width: 20px;
  touch-action: none;
  user-select: none;
}
.reader-rail::before, .reader-thumb::before {
  content: '';
  position: absolute;
  border-radius: 10px;
}
.reader-rail::before {
  inset: 4px 3px 4px auto;
  width: 12px;
  background: rgb(128 128 128 / 16%);
  opacity: 0;
  transition: opacity 150ms ease;
}
.reader-thumb {
  position: absolute;
  inset: 0 0 auto;
  opacity: 0;
  transition: opacity 200ms ease;
}
.visible .reader-thumb, .visible.expanded::before {
  opacity: 1;
  transition-duration: 90ms;
}
.reader-thumb::before {
  inset: 4px 0;
  margin: auto;
  width: 5px;
  background: rgb(38 42 50 / 55%);
  box-shadow: 0 0 0 1px rgb(255 255 255 / 58%);
  transform: translateX(1px);
  transition: width 130ms ease, background-color 130ms ease;
}
.expanded .reader-thumb::before {
  width: 9px;
  background: rgb(38 42 50 / 72%);
}
.visible .reader-thumb { cursor: grab; }
.dragging, .dragging .reader-thumb { cursor: grabbing; }
.dragging .reader-thumb::before {
  width: 10px;
  background: #f58216;
}
</style>
