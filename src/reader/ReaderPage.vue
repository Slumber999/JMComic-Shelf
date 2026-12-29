<script setup lang="ts">
import { ref, watch } from 'vue'
import { useI18n } from '../i18n.ts'
import jmLoading from '../assets/jm-loading.gif'
import { drawPageBlocks } from './pageBlocks.ts'

const props = defineProps<{
  src: string
  ratio?: number
  index: number
  blocks: number
  nearby: boolean
  pagedWidth?: number
  current: boolean
}>()
const emit = defineEmits<{ ready: []; resizing: [] }>()
const { t } = useI18n()
const attempt = ref(0)
const failed = ref(false)

function retry() {
  // 仅重建出错的页，保留相邻页和滚动位置。
  loaded.value = false
  failed.value = false
  attempt.value++
}
const image = ref<HTMLImageElement>()
const canvas = ref<HTMLCanvasElement>()
const loaded = ref(false)

// 原图始终参与排版，只有附近的切图页才分配绘图缓冲。
watch(
  canvas,
  (_, previous) => {
    if (previous) previous.width = previous.height = 0
  },
  { flush: 'sync' },
)

watch(
  [loaded, canvas, () => props.blocks],
  () => {
    if (!loaded.value || !image.value || failed.value) return
    if (props.blocks > 1) {
      if (!canvas.value) return
      try {
        failed.value = !drawPageBlocks(image.value, canvas.value, props.blocks)
      } catch (error) {
        console.error(error)
        failed.value = true
      }
    }
    if (props.pagedWidth && !failed.value) emit('ready')
  },
  { flush: 'post' },
)

function onLoad() {
  if (!props.pagedWidth) emit("resizing")
  loaded.value = true
}
</script>

<template>
  <img
    :key="attempt"
    ref="image"
    crossorigin="anonymous"
    loading="lazy"
    decoding="async"
    :fetchpriority="current ? 'high' : 'low'"
    :src="src"
    :draggable="false"
    alt=""
    :class="pagedWidth ? 'block max-h-full object-contain' : 'block w-full h-auto'"
    :style="{
      aspectRatio: !pagedWidth && (!loaded || failed) ? String(1 / (ratio || 1)) : undefined,
      opacity: blocks > 1 || failed ? 0 : 1,
      position: pagedWidth && blocks > 1 ? 'absolute' : undefined,
      maxWidth: pagedWidth ? pagedWidth + '%' : undefined,
    }"
    :data-content-edge="pagedWidth && blocks <= 1 ? '' : undefined"
    @load="onLoad"
    @error="failed = true" />
  <canvas
    v-if="blocks > 1 && nearby && !failed"
    ref="canvas"
    :class="pagedWidth ? 'block max-h-full object-contain' : 'absolute inset-0 w-full h-full'"
    :data-content-edge="pagedWidth ? '' : undefined"
    :style="{ maxWidth: pagedWidth ? pagedWidth + '%' : undefined }" />
  <div
    v-if="failed || (!loaded && nearby)"
    class="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-2 text-gray-400 text-xs">
    <template v-if="failed">
      <slot name="failure"><span>{{ t('reader.imageFailed') }} · {{ index + 1 }}</span></slot>
      <button type="button" class="retry pointer-events-auto" @click.stop="retry">{{ t('common.retry') }}</button>
    </template>
    <template v-else>
      <img :src="jmLoading" class="h-36 w-36 max-w-full object-contain" alt="" />
      <span>{{ index + 1 }}</span>
    </template>
  </div>
</template>
<style scoped>
.retry {
  border: 1px solid #e8e5e1;
  background: white;
  border-radius: 6px;
  padding: 5px 16px;
  cursor: pointer;
  color: #444;
}
.retry:hover {
  color: #e5680a;
  border-color: currentColor;
}
</style>
