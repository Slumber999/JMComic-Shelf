<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref } from 'vue'
import { PhCopy, PhMagnifyingGlass } from '@phosphor-icons/vue'
import { useMessage } from 'naive-ui'
import { useI18n } from '../i18n.ts'

export type TextQuery = { kind: 'comic' | 'novel'; keyword: string }
const emit = defineEmits<{ search: [query: TextQuery] }>()
const { t } = useI18n()
const message = useMessage()
const menu = ref<HTMLElement>()
const shown = ref(false)
let frame = 0
let selecting = false

function scope(node: Node | null) {
  const element = node instanceof Element ? node : node?.parentElement
  return element?.closest<HTMLElement>('[data-search-text]')
}

function selection() {
  const sel = window.getSelection()
  if (!sel || sel.isCollapsed || !sel.rangeCount) return
  const root = scope(sel.anchorNode)
  if (!root || root !== scope(sel.focusNode) || root.closest('[inert]')) return
  const text = sel.toString()
  if (!text.trim()) return
  return { root, text, range: sel.getRangeAt(0) }
}

function clear() {
  shown.value = false
  window.getSelection()?.removeAllRanges()
}

function search() {
  const selected = selection()
  if (!selected) return
  const kind = selected.root.dataset.searchText === 'novel' ? 'novel' : 'comic'
  const keyword = selected.text.trim().replace(/\s+/g, ' ')
  clear()
  selected.root.dispatchEvent(new Event('selection-search', { bubbles: true }))
  emit('search', { kind, keyword })
}

async function copy() {
  const selected = selection()
  if (!selected) return
  try {
    await navigator.clipboard.writeText(selected.text)
    clear()
    message.success(t('common.copied'))
  } catch {
    message.error(t('common.copyFailed'))
  }
}

// Android 使用系统浮动操作栏，保留原生选区手柄和输入框的编辑菜单。
function nativeAction(action: 'labels' | 'search' | 'copy') {
  if (action === 'search') return search()
  if (action === 'copy') return selection()?.text
  if (!selection()) return
  shown.value = false
  return [t('tab.search'), t('common.copy')]
}
const host = window as Window & { __jmSelection?: typeof nativeAction }
const native = /Android/i.test(navigator.userAgent) && !!(window as Window & { JMGallery?: unknown }).JMGallery

function position() {
  frame = 0
  const selected = selection()
  const el = menu.value
  if (!selected || !el || selecting || native) {
    shown.value = false
    return
  }
  const rect = selected.range.getBoundingClientRect()
  const bounds = selected.root.getBoundingClientRect()
  const top = Math.max(rect.top, bounds.top, 0)
  const bottom = Math.min(rect.bottom, bounds.bottom, innerHeight)
  if (bottom <= top || rect.right <= 0 || rect.left >= innerWidth) {
    shown.value = false
    return
  }
  const x = (rect.left + rect.right - el.offsetWidth) / 2
  const y = top >= el.offsetHeight + 16 ? top - el.offsetHeight - 8 : bottom + 8
  el.style.left = Math.max(8, Math.min(x, innerWidth - el.offsetWidth - 8)) + 'px'
  el.style.top = Math.max(8, Math.min(y, innerHeight - el.offsetHeight - 8)) + 'px'
  shown.value = true
}

function schedule() {
  if (!frame && !native) frame = requestAnimationFrame(position)
}

function down(event: PointerEvent) {
  if (menu.value?.contains(event.target as Node)) return
  selecting = event.pointerType === 'mouse' && event.button === 0
  if (shown.value && event.button === 0 && !event.shiftKey) clear()
}

function up() {
  selecting = false
  schedule()
}

function click(event: MouseEvent) {
  // 拖选结束时浏览器仍会派发 click，不能打开卡片或触发回复。
  if (menu.value?.contains(event.target as Node)) return
  const selected = selection()
  if (!selected || !(event.target instanceof Node)) return
  if (selected.root.contains(event.target) || event.target.contains(selected.root)) {
    event.stopPropagation()
    event.preventDefault()
  }
}

function dismiss(event: KeyboardEvent) {
  if (shown.value && event.key === 'Escape') {
    event.stopPropagation()
    event.preventDefault()
    clear()
  }
}

function onScroll() {
  shown.value = false
}

const listeners = new AbortController()
onMounted(() => {
  const options = { capture: true, signal: listeners.signal }
  document.addEventListener('click', click, options)
  host.__jmSelection = nativeAction
  if (native) return
  document.addEventListener('selectionchange', schedule, options)
  document.addEventListener('pointerdown', down, options)
  document.addEventListener('pointerup', up, options)
  document.addEventListener('pointercancel', up, options)
  document.addEventListener('keydown', dismiss, options)
  document.addEventListener('scroll', onScroll, options)
  window.addEventListener('resize', schedule, options)
})
onBeforeUnmount(() => {
  listeners.abort()
  cancelAnimationFrame(frame)
  delete host.__jmSelection
})
</script>

<template>
  <Teleport to="body">
    <div
      v-if="!native"
      ref="menu"
      class="selection-menu"
      :class="{ open: shown }"
      @mousedown.prevent
      @pointerdown.stop
      @contextmenu.prevent>
      <button type="button" @click="search"><PhMagnifyingGlass :size="16" />{{ t('tab.search') }}</button>
      <button type="button" @click="copy"><PhCopy :size="16" />{{ t('common.copy') }}</button>
    </div>
  </Teleport>
</template>

<style>
[data-search-text] {
  -webkit-user-select: text;
  user-select: text;
  cursor: text;
}
[data-search-text]::selection, [data-search-text] ::selection {
  background: #ff962e55;
}
</style>
<style scoped>
.selection-menu {
  position: fixed;
  z-index: 100000;
  visibility: hidden;
  display: flex;
  align-items: center;
  padding: 4px;
  background: white;
  border: 1px solid #e7e8eb;
  border-radius: 10px;
  box-shadow: 0 4px 16px #20263820;
  user-select: none;
}
.selection-menu.open { visibility: visible; }
button {
  display: flex;
  align-items: center;
  gap: 6px;
  background: none;
  color: #34373d;
  border: none;
  border-radius: 6px;
  font-size: 14px;
  padding: 7px 12px;
  cursor: pointer;
}
button:first-child { color: #cf5d00; }
button:hover { background: #fff1e4; }
</style>
