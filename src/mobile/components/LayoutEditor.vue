<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch, type Component } from 'vue'
import {
  PhArrowCounterClockwise,
  PhBookmarkSimple,
  PhBooks,
  PhCaretDoubleDown,
  PhCaretDoubleUp,
  PhChatCircleDots,
  PhDotsSixVertical,
  PhGearSix,
  PhHand,
  PhHardDrives,
  PhListDashes,
  PhMagnifyingGlass,
  PhMinus,
  PhCalendarBlank,
  PhChartBar,
  PhClockCounterClockwise,
  PhPlus,
  PhSquare,
  PhSquaresFour,
  PhTag,
  PhX,
} from '@phosphor-icons/vue'
import { useI18n } from '../../i18n.ts'
import {
  arrange,
  defaults,
  readerRows,
  divider,
  moveReaderItem,
  addReaderSpacer,
  removeReaderSpacer,
  isReaderSpacer,
  layoutDraft,
  canHideItems,
  saveLayout,
  type LayoutGroup,
} from '../layoutPreferences.ts'
import { useSearchCategories } from '../searchCategories.ts'
import { readerHand } from '../useReaderHand.ts'
import { useOverlayLayer } from '../useNavStack.ts'

const emit = defineEmits<{ close: [] }>()
const { t } = useI18n()
const draft = ref(layoutDraft())
const initial = JSON.stringify(draft.value)
const group = ref<LayoutGroup>('pages')
const tabs = ['pages', 'categories', 'home', 'reader'] as const

const reading = computed(() => group.value === 'readerRail' || group.value === 'readerTools')
const categories = useSearchCategories()
const meta: Record<string, [string, Component]> = {
  search: ['tab.search', PhMagnifyingGlass],
  favorite: ['tab.favorite', PhBookmarkSimple],
  local: ['tab.downloaded', PhHardDrives],
  comments: ['common.comments', PhChatCircleDots],
  settings: ['mobile.menuSettings', PhGearSix],
  prev: ['mobile.readerPrevChapter', PhCaretDoubleUp],
  catalog: ['mobile.readerCatalog', PhListDashes],
  next: ['mobile.readerNextChapter', PhCaretDoubleDown],
  back: ['mobile.back', PhX],
  hand: ['mobile.readerHandLabel', PhHand],
  latest: ['ranking.all', PhSquaresFour],
  novel: ['tab.novel', PhBooks],
  ranking: ['tab.ranking', PhChartBar],
  weekly: ['mobile.weeklyUpdate', PhCalendarBlank],
  officialTags: ['layout.officialTags', PhTag],
  savedTags: ['layout.savedTags', PhBookmarkSimple],
  localTags: ['downloaded.localTags', PhHardDrives],
  history: ['search.history', PhClockCounterClockwise],
  recent: ['layout.recent', PhBooks],
}
function icon(id: string) {
  if (isReaderSpacer(id)) return PhSquare
  return meta[id]?.[1] ?? PhTag
}
function label(id: string) {
  if (isReaderSpacer(id)) return t('layout.spacer')
  if (group.value === 'categories') return categories.value.find((item) => item.id === id)?.label ?? id
  return t(id === 'favorite' && reading.value ? 'favoriteButton.titleFavorite' : (meta[id]?.[0] ?? id))
}

const items = computed(() =>
  reading.value
    ? readerRows(draft.value)
    : arrange(
        group.value,
        draft.value,
        group.value === 'categories' ? categories.value.map((item) => item.id) : defaults[group.value],
      ),
)
const hint = computed(() => t('layout.' + (reading.value ? 'reader' : group.value) + 'Hint'))
const error = ref(false)
const scroller = ref<HTMLElement>()
const editor = ref<HTMLElement>()
const list = ref<HTMLElement>()
const previousFocus = document.activeElement as HTMLElement | null
const discardOpen = ref(false)
useOverlayLayer(ref(true), requestClose)
useOverlayLayer(discardOpen)
const highlighted = ref<string>()
const lastHidden = ref<string>()
let highlightTimer: ReturnType<typeof setTimeout> | undefined
let undoTimer: ReturnType<typeof setTimeout> | undefined
function highlight(id: string) {
  clearTimeout(highlightTimer)
  highlighted.value = id
  highlightTimer = setTimeout(() => {
    highlighted.value = undefined
  }, 900)
}
function vibrate(ms: number) {
  if (typeof navigator.vibrate === 'function') navigator.vibrate(ms)
}

function requestClose() {
  if (discardOpen.value) discardOpen.value = false
  else if (drag.value) finish()
  else if (JSON.stringify(draft.value) !== initial) discardOpen.value = true
  else emit('close')
}
onMounted(() => editor.value?.focus())
onBeforeUnmount(() => {
  cancelAnimationFrame(frame)
  clearTimeout(highlightTimer)
  clearTimeout(undoTimer)
  previousFocus?.focus({ preventScroll: true })
})
watch(group, () => {
  lastHidden.value = highlighted.value = undefined
  if (scroller.value) scroller.value.scrollTop = 0
})

function changeOrder(visible: string[]) {
  const { order, hidden } = items.value
  let index = 0
  const next = order.map((id) => (hidden.includes(id) ? id : visible[index++]!))
  // 网络未就绪时保留当前缺席的服务端分类配置。
  const saved = draft.value[group.value]
  const missing = saved?.order.filter((id) => !order.includes(id)) ?? []
  draft.value[group.value] = { order: [...next, ...missing], hidden: saved?.hidden ?? hidden }
}

function resetGroup() {
  lastHidden.value = highlighted.value = undefined
  error.value = false
  delete draft.value[group.value]
  if (reading.value) {
    delete draft.value.readerRail
    delete draft.value.readerTools
  }
}
function addSpace() {
  const id = addReaderSpacer(draft.value)
  highlight(id)
  vibrate(10)
  void nextTick(() => list.value?.querySelector('.highlight')?.scrollIntoView({ block: 'nearest' }))
}
function toggle(id: string) {
  if (reading.value && isReaderSpacer(id)) {
    removeReaderSpacer(draft.value, id)
    vibrate(10)
    return
  }
  if (!canHideItems(group.value)) return
  const key = reading.value && arrange('readerTools', draft.value).order.includes(id) ? 'readerTools' : group.value
  const order = reading.value ? arrange(key, draft.value).order : items.value.order
  const old = draft.value[key]
  const hidden = new Set(old?.hidden ?? arrange(key, draft.value, order).hidden)
  if (hidden.has(id)) {
    hidden.delete(id)
    if (lastHidden.value === id) lastHidden.value = undefined
    highlight(id)
  } else {
    hidden.add(id)
    clearTimeout(undoTimer)
    lastHidden.value = id
    undoTimer = setTimeout(() => {
      lastHidden.value = undefined
    }, 4500)
  }
  draft.value[key] = { order: [...new Set([...order, ...(old?.order ?? [])])], hidden: [...hidden] }
  if (!drag.value) vibrate(10)
}

function move(id: string, target: number) {
  const visible = [...items.value.visible]
  const at = visible.indexOf(id)
  if (at < 0 || target === at || target < 0 || target >= visible.length) return
  if (reading.value) {
    const boundary = visible.indexOf(divider)
    const crossing = at < boundary ? target >= boundary : target <= boundary
    moveReaderItem(draft.value, id, target)
    vibrate(crossing ? 28 : 8)
    if (!drag.value) highlight(id)
    return
  }
  visible.splice(at, 1)
  visible.splice(target, 0, id)
  changeOrder(visible)
  vibrate(8)
  if (!drag.value) highlight(id)
  void nextTick(() => {
    // 按排序后的布局位置滚动，避免动画中的 transform 造成偏移或带动整个编辑页。
    const strip = editor.value?.querySelector<HTMLElement>('.preview .categories')
    const chip = strip?.children[target] as HTMLElement | undefined
    if (!strip || !chip) return
    const right = chip.offsetLeft + chip.offsetWidth
    if (chip.offsetLeft < strip.scrollLeft) strip.scrollLeft = chip.offsetLeft
    else if (right > strip.scrollLeft + strip.clientWidth) strip.scrollLeft = right - strip.clientWidth
  })
}

let frame = 0
const drag = ref<{
  id: string
  pointer: number
  y: number
  startY: number
  moved: boolean
  hidden: boolean
  offset: number
  left: number
  width: number
  height: number
  before: ReturnType<typeof layoutDraft>
}>()
const focusedId = computed(() => drag.value?.id ?? highlighted.value)
const targetArea = computed(() => {
  if (!reading.value || !drag.value || items.value.hidden.includes(drag.value.id)) return ''
  const { visible } = items.value
  return visible.indexOf(drag.value.id) < visible.indexOf(divider) ? 'readerRail' : 'readerTools'
})

function start(event: PointerEvent, id: string, hidden = false) {
  if (event.button !== 0 || drag.value || !list.value) return
  const handle = event.currentTarget as HTMLElement
  const rect = (hidden ? handle : handle.parentElement!).getBoundingClientRect()
  const drop = list.value.getBoundingClientRect()
  const height = hidden ? (reading.value ? 46 : 55) : rect.height
  list.value.setPointerCapture(event.pointerId)
  highlighted.value = undefined
  drag.value = {
    id,
    pointer: event.pointerId,
    y: event.clientY,
    startY: event.clientY,
    moved: false,
    hidden,
    offset: hidden ? height / 2 : event.clientY - rect.top,
    left: drop.left,
    width: drop.width,
    height,
    before: { ...draft.value },
  }
}

function update() {
  frame = 0
  const d = drag.value
  const host = scroller.value
  if (!d || !host || !list.value) return
  if (!d.moved && Math.abs(d.startY - d.y) < 4) return
  if (!d.moved) vibrate(14)
  d.moved = true
  const box = host.getBoundingClientRect()
  const top = Math.max(box.top, editor.value?.querySelector('.overview')?.getBoundingClientRect().bottom ?? box.top)
  const speed = Math.max(0, d.y - box.bottom + 35) - Math.max(0, top + 35 - d.y)
  if (speed) {
    const before = host.scrollTop
    host.scrollTop += Math.max(-10, Math.min(10, speed / 4))
    if (host.scrollTop !== before) frame = requestAnimationFrame(update)
  }
  const drop = list.value.getBoundingClientRect()
  if (d.hidden && items.value.hidden.includes(d.id)) {
    if (d.y > drop.bottom + 12) return
    toggle(d.id)
    vibrate(20)
  }
  const index = Math.round((d.y - d.offset - drop.top) / d.height)
  move(d.id, Math.max(0, Math.min(items.value.visible.length - 1, index)))
}

function eventMove(event: PointerEvent) {
  if (drag.value?.pointer !== event.pointerId) return
  drag.value.y = event.clientY
  if (!frame) frame = requestAnimationFrame(update)
}

function finish(event?: PointerEvent) {
  const d = drag.value
  if (!d || (event && event.pointerId !== d.pointer)) return
  cancelAnimationFrame(frame)
  if (event?.type === 'pointerup') {
    d.y = event.clientY
    update()
    cancelAnimationFrame(frame)
    if (d.hidden && !d.moved) toggle(d.id)
    if (items.value.visible.includes(d.id)) highlight(d.id)
  } else {
    draft.value = d.before
    highlighted.value = undefined
  }
  frame = 0
  drag.value = undefined
}

function commit() {
  try {
    saveLayout(draft.value)
    emit('close')
  } catch {
    error.value = true
  }
}
</script>

<template>
  <Teleport to="body">
    <div
      ref="editor"
      class="layout-editor"
      :class="{ sorting: drag }"
      role="dialog"
      aria-modal="true"
      tabindex="-1"
      :aria-label="t('layout.title')"
      @keydown.esc.stop.prevent="requestClose"
      @pointerdown.stop
      @click.stop>
      <header>
        <button @click="requestClose">{{ t('common.cancel') }}</button>
        <strong>{{ t('layout.title') }}</strong>
        <button class="done" @click="commit">{{ t('layout.save') }}</button>
      </header>
      <main ref="scroller">
        <div class="content">
          <div class="overview">
            <nav>
              <button
                v-for="tab in tabs"
                :key="tab"
                :aria-pressed="tab === 'reader' ? reading : group === tab"
                @click="group = tab === 'reader' ? 'readerRail' : tab">
                {{ t('layout.' + tab) }}
              </button>
            </nav>
            <div
              :key="group"
              class="preview"
              :class="{ dark: reading, left: readerHand === 'left' }"
              :aria-label="t('layout.preview')">
              <template v-if="reading">
                <div class="phone">
                  <div class="paper">
                    <i />
                    <i />
                    <i />
                  </div>
                  <div class="rail-preview" :class="{ target: targetArea === 'readerRail' }">
                    <component
                      v-for="id in arrange('readerRail', draft).visible"
                      :key="id"
                      :is="icon(id)"
                      :size="11"
                      :class="{ accent: focusedId === id }" />
                  </div>
                  <div class="tools-preview" :class="{ target: targetArea === 'readerTools' }">
                    <component
                      v-for="id in arrange('readerTools', draft).visible"
                      :key="id"
                      :is="icon(id)"
                      :size="11"
                      :class="{ accent: focusedId === id }" />
                  </div>
                </div>
                <div class="reader-guide">
                  <strong>{{ t('layout.preview') }}</strong>
                  <p>{{ hint }}</p>
                  <button @click="resetGroup">
                    <PhArrowCounterClockwise :size="14" />
                    {{ t('layout.reset') }}
                  </button>
                </div>
              </template>
              <template v-else>
                <div v-if="group === 'categories'" class="fake-input">
                  <PhMagnifyingGlass :size="14" />
                  {{ t('tab.search') }}
                </div>
                <TransitionGroup name="shift" tag="div" :class="group">
                  <span v-for="id in items.visible" :key="id" :class="{ 'preview-focus': focusedId === id }">
                    <component v-if="group === 'pages'" :is="icon(id)" :size="22" />
                    {{ label(id) }}
                  </span>
                </TransitionGroup>
                <small v-if="!items.visible.length">
                  {{ t(group === 'home' ? 'layout.emptyHome' : 'layout.empty') }}
                </small>
              </template>
            </div>
          </div>
          <div class="heading">
            <strong>
              {{ t(reading ? 'layout.readerRail' : 'layout.order') }}
              <small>{{ reading ? items.visible.indexOf(divider) : items.visible.length }}</small>
            </strong>
            <button v-if="reading" type="button" @click="addSpace">
              <PhPlus :size="14" />
              {{ t('layout.addSpace') }}
            </button>
            <button v-else @click="resetGroup">
              <PhArrowCounterClockwise :size="14" />
              {{ t('layout.reset') }}
            </button>
          </div>
          <p v-if="!reading">{{ hint }}</p>
          <p v-if="group === 'categories' && !categories.some((item) => item.category)">
            {{ t('layout.categoriesPending') }}
          </p>
          <div
            :key="group"
            ref="list"
            :class="{ unified: reading }"
            class="list"
            @pointermove="drag && eventMove($event)"
            @pointerup="finish"
            @pointercancel="finish"
            @lostpointercapture="finish">
            <p v-if="!items.visible.length" class="drop-zone">{{ t('layout.drop') }}</p>
            <TransitionGroup name="shift">
              <template v-for="(id, index) in items.visible" :key="group + id">
                <div v-if="reading && id === divider" class="divider">
                  <strong>{{ t('layout.readerTools') }}</strong>
                  <small>{{ items.visible.length - index - 1 }}</small>
                </div>
                <div v-else class="row" :class="{ gap: drag?.id === id, highlight: highlighted === id }">
                  <component :is="icon(id)" class="symbol" :size="19" />
                  <span>{{ label(id) }}</span>
                  <button
                    v-if="canHideItems(group)"
                    class="hide"
                    :aria-label="isReaderSpacer(id) ? t('layout.removeSpace') : t('layout.hide') + label(id)"
                    @click="toggle(id)">
                    <PhMinus :size="14" weight="bold" />
                  </button>
                  <button
                    class="handle"
                    :aria-label="t('layout.drag') + label(id)"
                    @pointerdown.prevent="start($event, id)"
                    @keydown.up.prevent="move(id, index - 1)"
                    @keydown.down.prevent="move(id, index + 1)">
                    <PhDotsSixVertical :size="24" weight="bold" />
                  </button>
                </div>
              </template>
            </TransitionGroup>
          </div>
          <template v-if="items.hidden.length">
            <div class="heading">
              <strong>
                {{ t('layout.hidden') }}
                <small>{{ items.hidden.length }}</small>
              </strong>
            </div>
            <p>{{ t('layout.hiddenHint') }}</p>
            <div class="hidden-list">
              <button
                v-for="id in items.hidden"
                :key="id"
                @pointerdown.prevent="start($event, id, true)"
                @click="!$event.detail && toggle(id)"
                :aria-label="t('layout.restore') + label(id)">
                <PhPlus :size="14" weight="bold" />
                {{ label(id) }}
              </button>
            </div>
          </template>
        </div>
      </main>
      <div v-if="discardOpen" class="discard" @click.self="discardOpen = false">
        <section role="alertdialog" aria-modal="true" :aria-label="t('layout.discardTitle')">
          <strong>{{ t('layout.discardTitle') }}</strong>
          <div>
            <button @click="emit('close')">{{ t('layout.discard') }}</button>
            <button class="accent" @click="discardOpen = false">{{ t('layout.keepEditing') }}</button>
          </div>
        </section>
      </div>
      <div v-else-if="lastHidden && !drag" class="undo-hide">
        {{ t('layout.hiddenItem', { name: label(lastHidden) }) }}
        <button class="accent" @click="toggle(lastHidden)">{{ t('undo.action') }}</button>
      </div>
      <p v-if="error" role="alert">{{ t('layout.error') }}</p>
      <div
        v-if="drag"
        class="row floating"
        :class="{ compact: reading }"
        :style="{
          top: 0,
          transform: 'translate3d(0,' + (drag.y - drag.offset) + 'px,0)',
          left: drag.left + 'px',
          width: drag.width + 'px',
        }">
        <component :is="icon(drag.id)" :size="19" />
        <span>{{ label(drag.id) }}</span>
        <PhDotsSixVertical :size="24" weight="bold" />
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.layout-editor {
  position: fixed;
  inset: 0;
  z-index: 4000;
  display: flex;
  flex-direction: column;
  background: #f6f6f8;
  color: #25272c;
  font:
    14px/1.45 system-ui,
    sans-serif;
  outline: none;
  user-select: none;
  overscroll-behavior: none;
  -webkit-tap-highlight-color: transparent;
}
button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  cursor: pointer;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  padding: 0;
}
button:focus-visible {
  outline: 2px solid #ff8c31;
  outline-offset: -2px;
}
.sorting button {
  pointer-events: none;
}
button:active {
  opacity: 0.7;
}
header {
  display: grid;
  grid-template-columns: 64px 1fr 64px;
  background: white;
  border-bottom: 1px solid #ececef;
  padding: env(safe-area-inset-top) 6px 0;
  line-height: 52px;
  text-align: center;
  font-size: 16px;
}
header button {
  font-size: 14px;
  color: #686a72;
}
header .done {
  color: #ce5900;
  font-weight: 650;
}
main {
  overflow: auto;
  overscroll-behavior: contain;
  flex: 1;
}
.content {
  margin: auto;
  max-width: 560px;
  padding: 16px 16px calc(32px + env(safe-area-inset-bottom));
}
nav {
  display: flex;
  gap: 4px;
  padding: 4px;
  background: #e9eaee;
  border-radius: 13px;
}
nav button {
  flex: 1;
  border-radius: 10px;
  height: 36px;
  color: #656973;
  font-size: 13px;
}
nav button[aria-pressed='true'] {
  background: white;
  color: #222;
  font-weight: 650;
  box-shadow: 0 1px 4px #171a2514;
}
.preview {
  position: relative;
  background: white;
  border-radius: 16px;
  margin-top: 14px;
  padding: 16px 12px;
  overflow: hidden;
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.pages,
.categories {
  display: flex;
  align-items: center;
  font-size: 12px;
}
.pages span {
  flex: 1;
  display: grid;
  justify-items: center;
  gap: 8px;
  white-space: nowrap;
  color: #5a5e66;
  font-size: clamp(10px, 3vw, 13px);
}
.pages svg {
  background: #f2f3f6;
  border-radius: 13px;
  padding: 10px;
  box-sizing: content-box;
}
.pages .preview-focus svg,
.pages:not(:has(.preview-focus)) span:first-child svg {
  background: #fff0e2;
  color: #ee7100;
}
.fake-input {
  padding: 8px 12px;
  display: flex;
  align-items: center;
  gap: 6px;
  color: #98999d;
  background: #f6f6f8;
  border-radius: 9px;
  font-size: 12px;
}
.categories {
  position: relative;
  gap: 6px;
  overflow-x: auto;
  scrollbar-width: none;
}
.categories span,
.hidden-list button {
  white-space: nowrap;
  padding: 6px 12px;
  color: #804623;
  border-radius: 18px;
  background: #fff5eb;
}
.categories .preview-focus {
  background: #ff7a00;
  color: white;
}
.preview.dark {
  flex-direction: row;
  align-items: center;
  justify-content: center;
  gap: clamp(14px, 6vw, 32px);
  padding: 12px 16px;
}
.phone {
  position: relative;
  flex: none;
  width: 104px;
  height: 184px;
  background: #24262a;
  border: 3px solid #303237;
  border-radius: 14px;
  overflow: hidden;
  box-sizing: content-box;
}
.paper {
  position: absolute;
  inset: 11px 0 24px;
  background: #f4f3ee;
  display: grid;
  grid-template-columns: 1fr 1fr;
  padding: 5px;
  gap: 4px;
}
.paper i {
  background: #d5d6d8;
}
.paper i:first-child {
  grid-column: 1/-1;
  background: linear-gradient(145deg, #d9dce0 55%, #b7bbc2 55%);
}
.reader-guide {
  max-width: 185px;
  flex: 1;
}
.reader-guide p {
  margin: 8px 0 2px;
  line-height: 1.65;
}
.reader-guide button {
  color: #b94f00;
  height: 36px;
  font-size: 13px;
}
.rail-preview,
.tools-preview {
  position: absolute;
  display: flex;
  color: white;
  gap: 2px;
}
.rail-preview {
  max-height: calc(100% - 36px);
  flex-direction: column;
  bottom: 28px;
  right: 4px;
}
.rail-preview svg {
  box-sizing: content-box;
  padding: 3px;
  background: #303237dc;
  border-radius: 5px;
}
.tools-preview {
  inset: auto 4px 4px;
  justify-content: flex-end;
  padding-top: 4px;
  border-top: 2px solid #777;
}
.left .rail-preview {
  right: auto;
  left: 4px;
}
.left .tools-preview {
  flex-direction: row-reverse;
}
.accent {
  color: #ffad52;
}
.unified .row,
.row.compact,
.divider {
  height: 46px;
}
.divider {
  display: flex;
  align-items: center;
  background: #f6f6f8;
}
.unified.list {
  overflow: visible;
  background: transparent;
}
.unified .row:first-child,
.divider + .row {
  border-radius: 14px 14px 0 0;
}
.unified .row:has(+ .divider),
.unified .row:last-child {
  border-bottom-left-radius: 14px;
  border-bottom-right-radius: 14px;
}
.heading {
  display: flex;
  align-items: center;
  justify-content: space-between;
  min-height: 38px;
  margin-top: 11px;
}
.heading button {
  height: 38px;
  color: #b94f00;
  font-size: 13px;
}
small,
p {
  font-size: 12px;
  color: #717681;
}
small {
  font-weight: 400;
  margin-left: 4px;
}
p {
  margin: 0 0 12px;
}
[role='alert'] {
  text-align: center;
  color: #ad341c;
}
.list,
.hidden-list {
  border-radius: 16px;
  overflow: hidden;
  background: white;
}
.row {
  display: flex;
  align-items: center;
  padding-left: 16px;
  gap: 12px;
  height: 55px;
  box-sizing: border-box;
  box-shadow: inset 0 -1px #f2f2f5;
  background: white;
}
.row span {
  flex: 1;
  white-space: nowrap;
  text-overflow: ellipsis;
  overflow: hidden;
}
.symbol {
  color: #666b75;
}
.gap {
  background: #ffefde;
  box-shadow: inset 0 0 0 1px #ffd9b6;
  border-radius: 10px;
}
.gap > * {
  visibility: hidden;
}
.hide,
.handle {
  height: 100%;
  width: 44px;
  flex: none;
  color: #898e98;
}
.hide svg {
  background: #f2f2f5;
  color: #646872;
  box-sizing: content-box;
  padding: 4px;
  border-radius: 50%;
}
.handle {
  margin-left: -12px;
  cursor: grab;
  touch-action: none;
}
.hidden-list {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  padding: 12px;
}
.hidden-list button {
  min-height: 36px;
  font-size: 13px;
  color: #ac5008;
}
.floating {
  position: fixed;
  pointer-events: none;
  background: white;
  color: #c75800;
  border-radius: 13px;
  padding-right: 10px;
  box-shadow:
    0 6px 22px #5a351e26,
    0 0 0 1px #ffac5b;
}
.list .shift-leave-active,
.preview .shift-leave-active {
  display: none;
}
.shift-move {
  transition: transform 0.16s ease-out;
}
@media (prefers-reduced-motion: reduce) {
  .shift-move {
    transition: none;
  }
}
@media (max-height: 500px) and (min-width: 600px) {
  .content {
    max-width: none;
    display: grid;
    grid-template-columns: 40% 1fr;
    gap: 0 24px;
  }
  .content > * {
    grid-column: 2;
  }
  .content > .overview {
    position: sticky;
    grid-column: 1;
    top: 12px;
    grid-row: 1 / span 6;
    min-width: 0;
    align-self: start;
  }
}

.overview {
  position: sticky;
  top: 0;
  z-index: 2;
  background: #f6f6f8;
  padding: 6px 0;
}
.home {
  display: flex;
  gap: 6px;
  flex-wrap: wrap;
}
.home span {
  padding: 4px 8px;
  border-radius: 6px;
  background: #f6f6f8;
  font-size: 12px;
}
.row.highlight,
.home .preview-focus {
  background: #fff0e2;
  color: #b74b00;
}
.target {
  border-radius: 4px;
  outline: 1px solid #ffa558;
  outline-offset: 2px;
}
.hidden-list button {
  touch-action: none;
}
.drop-zone {
  padding: 16px;
  text-align: center;
}
.undo-hide {
  position: absolute;
  bottom: calc(16px + env(safe-area-inset-bottom));
  align-self: center;
  background: #292a2e;
  color: white;
  border-radius: 12px;
  padding: 8px 16px;
  z-index: 5;
}
.undo-hide button {
  margin-left: 12px;
  padding: 6px;
  color: #ffb066;
}
.discard {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  background: #0004;
  z-index: 6;
}
.discard section {
  padding: 22px;
  background: white;
  width: min(80vw, 310px);
  border-radius: 18px;
}
.discard section div {
  display: flex;
  justify-content: flex-end;
  gap: 22px;
  margin-top: 20px;
}
.discard button {
  padding: 8px 0;
}
@media (max-height: 500px) and (max-width: 599px) {
  .overview {
    position: static;
  }
}
</style>
