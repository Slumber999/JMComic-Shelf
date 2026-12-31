<script setup lang="ts" generic="T extends string | number">
defineProps<{
  items: readonly { id: T; label: string; title?: string }[]
  active: T
  secondary?: boolean
}>()
const emit = defineEmits<{ select: [id: T] }>()
</script>

<template>
  <div class="category-bar" :class="{ sub: secondary }">
    <button
      v-for="item in items"
      :key="item.id"
      class="category-chip"
      :class="{ active: active === item.id, sm: secondary }"
      :aria-pressed="active === item.id"
      :title="item.title"
      type="button"
      @click="emit('select', item.id)">
      {{ item.label }}
    </button>
  </div>
</template>

<style scoped>
.category-bar {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  padding-bottom: 2px;
  scrollbar-width: none;
}

.category-bar::-webkit-scrollbar {
  display: none;
}

.category-chip {
  flex: 0 0 auto;
  padding: 6px 14px;
  border: 1px solid #ffd6b0;
  border-radius: 999px;
  background: #fff;
  color: #d96200;
  font-size: 13px;
}

.category-chip.active {
  border-color: #ff7a00;
  background: #ff7a00;
  color: #fff;
  font-weight: 600;
}

/* 排行榜的周/月/总/日：比分类小一号，表示它属于当前分类的子选项 */
.category-chip.sm {
  padding: 4px 12px;
  font-size: 12px;
}

.category-bar.sub .category-chip {
  border-color: #e6e6e6;
  color: #666;
}

.category-bar.sub .category-chip.active {
  border-color: #ff7a00;
  background: #fff2e6;
  color: #d96200;
}
</style>
