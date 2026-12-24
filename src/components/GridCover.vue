<script setup lang="ts">
import { computed, ref } from 'vue'
import { PhBookOpen } from '@phosphor-icons/vue'
import { localCoverUrl } from '../reader/protocol.ts'

const props = defineProps<{ id: number; dir?: string | null; title: string }>()
const src = computed(() => localCoverUrl(props.id, props.dir, 320))
const failed = ref('')
</script>

<template>
  <button type="button" class="grid-cover" :title="title" :aria-label="title">
    <img
      v-if="failed !== src"
      :key="src"
      :src="src"
      alt=""
      :draggable="false"
      loading="lazy"
      decoding="async"
      referrerpolicy="no-referrer"
      @error="failed = src" />
    <template v-else>
      <PhBookOpen :size="28" />
      <small>JM{{ id }}</small>
    </template>
  </button>
</template>

<style scoped>
.grid-cover {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  aspect-ratio: 3/4;
  cursor: pointer;
  padding: 0;
  border: 0;
  overflow: hidden;
  background: #f5f4f2;
  color: #96918a;
  border-radius: 6px;
  position: relative;
}
.grid-cover img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.grid-cover:hover {
  color: #c8590b;
}
</style>
