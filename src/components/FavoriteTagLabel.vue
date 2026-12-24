<script setup lang="ts">
import { PhGear, PhCheck } from '@phosphor-icons/vue'
import { useI18n } from '../i18n.ts'
const editing = defineModel<boolean>({ required: true })
const { t } = useI18n()
</script>

<template>
  <span>
    <button
      type="button"
      class="manage-tags"
      :title="editing ? t('tagPicker.done') : t('tagPicker.manage')"
      :aria-pressed="editing"
      @click="editing = !editing">
      {{ t('mobile.favoriteTags') }}
      <component :is="editing ? PhCheck : PhGear" size="1em" />
    </button>
  </span>
</template>

<style scoped>
.manage-tags {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  border: 0;
  padding: 5px 0;
  margin: -5px 0;
  background: transparent;
  font: inherit;
  color: inherit;
  cursor: pointer;
}
</style>
