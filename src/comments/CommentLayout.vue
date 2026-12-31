<script setup lang="ts">
import { NDrawer, NDrawerContent } from 'naive-ui'

defineProps<{ inline?: boolean; loading: boolean }>()
const showing = defineModel<boolean>('showing', { required: true })
</script>

<template>
  <section
    v-if="inline"
    v-show="showing"
    class="detail-comments flex flex-1 flex-col px-3 pb-3"
    @contextmenu.stop>
    <slot name="header" />
    <div :key="Number(loading)" class="comment-scroll flex-1 overflow-y-auto">
      <slot />
    </div>
    <slot name="footer" />
  </section>
  <n-drawer v-else v-model:show="showing" placement="bottom" height="72%" :auto-focus="false">
    <n-drawer-content closable>
      <template #header><slot name="header" /></template>
      <slot />
      <template #footer><slot name="footer" /></template>
    </n-drawer-content>
  </n-drawer>
</template>

<style scoped>
.detail-comments {
  min-height: 240px;
}
.comment-scroll {
  overscroll-behavior: contain;
  overflow-wrap: anywhere;
}
</style>
