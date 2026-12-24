<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
import { PhFolderSimple, PhTag } from '@phosphor-icons/vue'
import { useI18n } from '../../i18n.ts'

export type FavoriteFilter = 'groups' | 'tags'

const props = defineProps<{
  active: FavoriteFilter | null
  showGroups: boolean
  groupCount: number
  selectedCount: number
}>()
const emit = defineEmits<{ toggle: [filter: FavoriteFilter] }>()
const { t } = useI18n()
const drawer = ref<HTMLElement>()
const tabs = ref<HTMLElement>()
const radius = 12
const gap = 8
const width = ref(0)
const height = ref(0)
const tabHeight = ref(0)
let observer: ResizeObserver | undefined

// 直接使用布局引擎的亚像素尺寸，避免 clientWidth 取整和页面切换时父级缩放的影响。
onMounted(() => {
  observer = new ResizeObserver((entries) => {
    for (const entry of entries) {
      if (entry.target === drawer.value) {
        width.value = entry.contentRect.width
        height.value = entry.contentRect.height
      } else {
        tabHeight.value = entry.contentRect.height
      }
    }
  })
  observer.observe(drawer.value!)
  observer.observe(tabs.value!)
})
onBeforeUnmount(() => observer?.disconnect())

// 选中按钮、内凹转角和面板共用一条闭合路径。右侧展开时镜像整条轮廓。
// 描边以路径为中心，向内留出半个 CSS 像素，避免外沿被 SVG 裁掉。
const outline = computed(() => {
  if (!props.active || !width.value || !tabHeight.value || height.value <= tabHeight.value) return ''
  const edge = 0.5
  const right = width.value - edge
  const bottom = height.value - edge
  const r = radius - edge
  const tabRight = props.showGroups ? (width.value - gap) / 2 - edge : right
  const shoulder = tabHeight.value + radius + edge
  const arc = `A ${r} ${r} 0 0 1`
  const join = props.showGroups
    ? `V ${tabHeight.value}
       A ${radius + edge} ${radius + edge} 0 0 0 ${tabRight + radius + edge} ${shoulder}
       H ${right - r}
       ${arc} ${right} ${shoulder + r}`
    : ''
  return `M ${edge} ${radius}
          ${arc} ${radius} ${edge}
          H ${tabRight - r}
          ${arc} ${tabRight} ${radius}
          ${join}
          V ${bottom - r}
          ${arc} ${right - r} ${bottom}
          H ${radius}
          ${arc} ${edge} ${bottom - r}
          Z`
})
</script>

<template>
  <div ref="drawer" class="filter-drawer" :style="{ '--radius': radius + 'px', '--gap': gap + 'px' }">
    <svg v-if="outline" class="drawer-surface" aria-hidden="true">
      <path
        :d="outline"
        :transform="active === 'tags' && showGroups ? `translate(${width} 0) scale(-1 1)` : undefined" />
    </svg>
    <div ref="tabs" class="tabs">
      <button v-if="showGroups" type="button" :aria-expanded="active === 'groups'" @click="emit('toggle', 'groups')">
        <ph-folder-simple :size="14" />
        <span>{{ t('favorite.groups.toggle', { count: groupCount }) }}</span>
      </button>
      <button type="button" :aria-expanded="active === 'tags'" @click="emit('toggle', 'tags')">
        <ph-tag :size="14" />
        <span>{{ selectedCount ? t('mobile.tagsSelected', { count: selectedCount }) : t('mobile.tagFilter') }}</span>
      </button>
    </div>
    <div v-if="active" class="panel" :class="{ joined: showGroups }">
      <slot />
    </div>
  </div>
</template>

<style scoped>
.filter-drawer {
  --surface: #fff;
  --line: #e8e8e8;
  position: relative;
  margin-top: -4px;
  min-width: 0;
}
.drawer-surface {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
  fill: var(--surface);
  stroke: var(--line);
}
.tabs {
  position: relative;
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: minmax(0, 1fr);
  gap: var(--gap);
}
.tabs button {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 40px;
  min-width: 0;
  padding: 9px 12px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--surface);
  color: #555;
  font-size: 13px;
  text-align: left;
}
.tabs button[aria-expanded='true'] {
  background: transparent;
  border-color: transparent;
  color: #333;
  font-weight: 600;
}
.tabs span {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.panel {
  position: relative;
  padding: 10px 12px 12px;
}
.panel.joined {
  padding-top: calc(var(--radius) + 10px);
}
</style>
