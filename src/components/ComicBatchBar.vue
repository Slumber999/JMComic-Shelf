<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { NButton } from 'naive-ui'
import ExportActions from './ExportActions.vue'
import { useI18n } from '../i18n.ts'

defineProps<{ count: number; disabled: boolean; pdfOnly?: boolean }>()
const emit = defineEmits<{ clear: []; page: []; cbz: []; pdf: [] }>()
const { t } = useI18n()
const bar = ref<HTMLElement>()
let observer: ResizeObserver | undefined

// 窄窗口换行后，列表末行仍然可以完整滚到浮动栏上方。
onMounted(() => {
  const element = bar.value
  const pane = element?.parentElement
  if (!element || !pane) return
  observer = new ResizeObserver(() => {
    pane.style.setProperty('--batch-space', pane.clientHeight - element.offsetTop + 8 + 'px')
  })
  observer.observe(element)
})
onBeforeUnmount(() => {
  observer?.disconnect()
  bar.value?.parentElement?.style.removeProperty('--batch-space')
})
</script>

<template>
  <div ref="bar" class="batch">
    <div class="batch-group">
      <span>{{ t('mobile.selectedCount', { count }) }}</span>
      <n-button size="small" @click="emit('clear')">{{ t('mobile.clearSelection') }}</n-button>
      <n-button size="small" @click="emit('page')">{{ t('desktop.selectPage') }}</n-button>
    </div>
    <slot name="before" />
    <div class="batch-group">
      <n-button v-if="pdfOnly" size="small" :disabled="disabled" @click="emit('pdf')">
        {{ t('downloaded.exportPdf') }}
      </n-button>
      <ExportActions v-else :disabled="disabled" @cbz="emit('cbz')" @pdf="emit('pdf')" />
      <slot />
    </div>
  </div>
</template>

<style scoped>
.batch, .batch-group {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  flex-wrap: wrap;
}
.batch {
  width: max-content;
  max-width: calc(100% - 16px);
  box-sizing: border-box;
  position: absolute;
  bottom: 44px;
  left: 50%;
  transform: translateX(-50%);
  background: white;
  border: 1px solid #eee;
  box-shadow: 0 3px 15px #0001;
  border-radius: 12px;
  white-space: nowrap;
  user-select: none;
  padding: 9px 14px;
  z-index: 2;
}
</style>
