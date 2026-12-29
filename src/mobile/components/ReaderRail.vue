<script setup lang="ts">
import { computed } from 'vue'
import {
  PhArrowClockwise,
  PhCaretDoubleDown,
  PhCaretDoubleUp,
  PhChatCircleDots,
  PhHandSwipeLeft,
  PhHandSwipeRight,
  PhListDashes,
  PhX,
} from '@phosphor-icons/vue'
import type { Comic } from '../../bindings.ts'
import BookmarkIcon from '../../components/BookmarkIcon.vue'
import FavoriteButton from '../../components/FavoriteButton.vue'
import { useI18n } from '../../i18n.ts'
import { isReaderSpacer, visibleItems } from '../layoutPreferences.ts'
import { setReaderHand } from '../useReaderHand.ts'

const props = defineProps<{
  hand: 'left' | 'right'
  hidden: boolean
  prevDisabled: boolean
  nextDisabled: boolean
  commentsDisabled: boolean
  showProgress: boolean
  novel?: boolean
  comic?: Comic
  comicId?: number
  isFavorite?: boolean
}>()
const { t } = useI18n()
const emit = defineEmits<{
  prev: []
  catalog: []
  comments: []
  next: []
  back: []
  layout: []
  retry: []
}>()

function available(id: string) {
  if (id === 'favorite') return !props.novel && !!props.comicId
  return id !== 'hand' || !props.novel
}

const side = computed(() => visibleItems('readerRail').filter(available))
const bottom = computed(() => {
  const items = visibleItems('readerTools').filter(available)
  if (props.novel) items.push('layout', 'retry')
  return items
})
const groups = computed(() => [
  { dock: false, items: side.value, size: 20 },
  { dock: true, items: bottom.value, size: 22 },
])
// 两栏可以独立清空。没有底部按钮或进度条时，侧栏让出对应的空间。
const sideOffset = computed(() => 16 + (bottom.value.length ? 56 : 0) + (props.showProgress ? 52 : 0))
</script>

<template>
  <template v-for="group in groups" :key="group.dock ? 'dock' : 'side'">
    <div
      v-if="group.items.length || (group.dock && showProgress)"
      :class="[group.dock ? 'reader-dock' : 'reader-side', 'hand-' + hand, { hidden, novel }]"
      :style="{ '--offset': sideOffset + 'px' }"
      :inert="hidden">
      <div v-if="group.dock && showProgress" class="reader-progress"><slot /></div>
      <div v-if="group.items.length" :class="group.dock ? 'reader-tools' : 'rail'">
        <template v-for="id in group.items" :key="id">
          <span v-if="isReaderSpacer(id)" class="reader-space" aria-hidden="true" />
          <button v-else-if="id === 'prev'" type="button" :disabled="prevDisabled" @click="emit('prev')">
            <ph-caret-double-up :size="group.size" />
            <span>{{ t('mobile.readerPrevChapter') }}</span>
          </button>
          <button v-else-if="id === 'catalog'" type="button" @click="emit('catalog')">
            <ph-list-dashes :size="group.size" />
            <span>{{ t('mobile.readerCatalog') }}</span>
          </button>
          <button v-else-if="id === 'comments'" type="button" :disabled="commentsDisabled" @click="emit('comments')">
            <ph-chat-circle-dots :size="group.size" />
            <span>{{ t('common.comments') }}</span>
          </button>
          <button v-else-if="id === 'next'" type="button" :disabled="nextDisabled" @click="emit('next')">
            <ph-caret-double-down :size="group.size" />
            <span>{{ t('mobile.readerNextChapter') }}</span>
          </button>
          <button v-else-if="id === 'back'" type="button" @click="emit('back')">
            <ph-x :size="group.size" />
            <span>{{ t('mobile.back') }}</span>
          </button>
          <FavoriteButton
            v-else-if="id === 'favorite' && comicId"
            :comic-id="comicId"
            :is-favorite="isFavorite"
            :show-temp="true"
            :comic="comic">
            <template #trigger="{ favorited }">
              <button type="button" :aria-pressed="favorited">
                <BookmarkIcon :width="group.size" :height="group.size" :filled="favorited" />
                <span>{{ t('favoriteButton.titleFavorite') }}</span>
              </button>
            </template>
          </FavoriteButton>
          <button v-else-if="id === 'hand'" type="button" @click="setReaderHand(hand === 'left' ? 'right' : 'left')">
            <component :is="hand === 'left' ? PhHandSwipeLeft : PhHandSwipeRight" :size="group.size" />
            <span>{{ t(hand === 'left' ? 'mobile.readerHandLeft' : 'mobile.readerHandRight') }}</span>
          </button>
          <button v-else-if="id === 'layout'" type="button" @click="emit('layout')">
            <strong style="font-size: 18px; line-height: 22px">Aa</strong>
            <span>{{ t('novel.layout') }}</span>
          </button>
          <button v-else-if="id === 'retry'" type="button" @click="emit('retry')">
            <ph-arrow-clockwise :size="22" />
            <span>{{ t('mobile.retry') }}</span>
          </button>
        </template>
      </div>
    </div>
  </template>
</template>

<style scoped>
.reader-side {
  position: absolute;
  bottom: calc(var(--offset) + env(safe-area-inset-bottom));
  z-index: 7;
  transition: opacity 0.2s ease;
  --head: 58px;
}

.reader-side.hand-left {
  left: calc(8px + env(safe-area-inset-left));
}

.reader-side.hand-right {
  right: calc(8px + env(safe-area-inset-right));
}

/* 侧栏在可用高度内按顺序从上向下排，横屏放不下时自动换列。 */
.rail {
  display: grid;
  max-height: calc(100vh - var(--offset) - var(--head, 8px) - env(safe-area-inset-top) - env(safe-area-inset-bottom));
  grid-template-rows: repeat(auto-fit, 46px);
  grid-auto-flow: column;
  gap: 8px;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.reader-dock {
  position: absolute;
  right: 0;
  bottom: 0;
  left: 0;
  z-index: 8;
  padding-bottom: env(safe-area-inset-bottom);
  border-top: 1px solid rgb(255 255 255 / 8%);
  background: #141414;
  transition: opacity 0.2s ease, transform 0.2s ease;
}

.reader-side.hidden,
.reader-dock.hidden {
  pointer-events: none;
  opacity: 0;
}

.reader-dock.hidden {
  transform: translateY(10px);
}

.reader-progress {
  padding: 6px calc(12px + env(safe-area-inset-right)) 2px calc(12px + env(safe-area-inset-left));
}

.reader-tools {
  display: flex;
  gap: 4px;
  padding: 2px calc(8px + env(safe-area-inset-right)) 6px calc(8px + env(safe-area-inset-left));
  overflow-x: auto;
  overscroll-behavior: contain;
}

/* 漫画左右手沿用整排镜像，小说只切换贴边方向。 */
.hand-right .reader-tools > :first-child {
  margin-left: auto;
}

.hand-left:not(.novel) .reader-tools {
  flex-direction: row-reverse;
}

.hand-left:not(.novel) .reader-tools > :first-child {
  margin-right: auto;
}

button {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  min-height: 46px;
  color: #fff;
  white-space: nowrap;
}

.reader-space {
  pointer-events: none;
  min-height: 46px;
}
.rail .reader-space {
  width: 46px;
}
.rail button {
  gap: 1px;
  width: 46px;
  padding: 4px 0;
  border: 1px solid rgb(255 255 255 / 14%);
  border-radius: 12px;
  background: rgb(18 18 18 / 62%);
  font-size: 9px;
  line-height: 1.1;
  backdrop-filter: blur(6px);
}

.reader-tools .reader-space,
.reader-tools button {
  flex: 0 1 56px;
  min-width: 40px;
  gap: 2px;
  padding: 2px 0;
  border: none;
  border-radius: 10px;
  background: none;
  font-size: 10px;
}

button:disabled {
  opacity: 0.35;
}

button:active:not(:disabled) {
  background: rgb(255 255 255 / 18%);
}

button[aria-pressed='true'] :deep(svg) {
  color: #ff7900;
}
</style>
