<script setup lang="ts">
defineProps<{ filled?: boolean }>()
</script>

<template>
  <svg viewBox="0 0 24 28" width="20" height="23" :fill="filled ? 'currentColor' : 'none'" aria-hidden="true">
    <path d="M3 25V4Q3 2 5 2H19Q21 2 21 4V25L12 19.5Z" stroke="currentColor" stroke-width="2.4" />
  </svg>
</template>

<style scoped>
.cover-bookmark {
  position: absolute;
  right: 6px;
  bottom: 7px;
  color: #ff7900;
  pointer-events: none;
  width: 16px;
  height: 18px;
}
</style>
