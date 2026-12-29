<script setup lang="ts">
import FavoriteTagLabel from '../../../components/FavoriteTagLabel.vue'
import { useTagManagement } from '../../../search/useTagManagement.ts'
import type { LocalTag, TagBlock } from '../../../bindings.ts'
import { useI18n } from '../../../i18n.ts'

const { t } = useI18n()
const { editingTags, removeFavoriteTag, library } = useTagManagement()

withDefaults(defineProps<{
  sections?: string[]
  blocks: TagBlock[]
  favoriteTags: string[]
  localTags: LocalTag[]
  selected: string[]
  emptyText: string
  clearText?: string
}>(), { sections: () => ['officialTags', 'savedTags', 'localTags'] })
const emit = defineEmits<{ select: [tag: string]; clear: [] }>()
</script>

<template>
  <div class="tag-groups">
    <template v-for="section in sections" :key="section">
    <template v-if="section === 'officialTags'">
    <div v-for="block in blocks" :key="block.title" class="tag-group">
      <span class="tag-group-title">{{ block.title }}</span>
      <div class="tag-list">
        <button
          v-for="tag in block.content"
          :key="tag"
          class="tag"
          :class="{ current: selected.includes(tag) }"
          type="button"
          @click="emit('select', tag)">
          {{ tag }}
        </button>
      </div>
    </div>
    <p v-if="blocks.every((block) => block.content.length === 0)" class="tag-empty">{{ emptyText }}</p>
    </template>
    <div v-else-if="section === 'savedTags' && favoriteTags.length > 0" class="tag-group">
      <FavoriteTagLabel v-model="editingTags" class="tag-group-title" />
      <div class="tag-list">
        <button
          v-for="tag in favoriteTags"
          :key="tag"
          class="tag"
          :class="{ current: selected.includes(tag) }"
          type="button"
          :disabled="editingTags && library.saving"
          @click="editingTags ? removeFavoriteTag(tag) : emit('select', tag)">
          {{ tag }}<span v-if="editingTags">&nbsp;×</span>
        </button>
      </div>
    </div>
    <div v-else-if="section === 'localTags' && localTags.length > 0" class="tag-group">
      <span class="tag-group-title">{{ t('downloaded.localTags') }}</span>
      <div class="tag-list">
        <button
          v-for="tag in localTags"
          :key="tag.name"
          class="tag"
          :class="{ current: selected.includes(tag.name) }"
          type="button"
          @click="emit('select', tag.name)">
          {{ tag.name }}
        </button>
      </div>
    </div>
    <slot v-else :name="section" />
    </template>
    <div v-if="clearText !== undefined && selected.length > 0" class="tag-actions">
      <button class="tag-clear" type="button" @click="emit('clear')">{{ clearText }}</button>
    </div>
  </div>
</template>

<style scoped>
.tag-groups { display: flex; flex-direction: column; gap: 10px; padding: 0 12px 12px; }
.tag-group { display: flex; flex-direction: column; gap: 5px; }
.tag-group-title { color: #999; font-size: 11px; }
.tag-list { display: flex; flex-wrap: wrap; gap: 6px; }
.tag { padding: 4px 10px; border: 1px solid #eee; border-radius: 999px; background: #fafafa; color: #555; font-size: 12px; }
.tag.current { border-color: #ff7a00; background: #ff7a00; color: #fff; font-weight: 600; }
.tag-actions { display: flex; align-items: center; gap: 8px; padding-top: 2px; }
.tag-clear { padding: 5px 11px; border: none; background: none; color: #999; font-size: 12px; }
.tag-empty { margin: 0; color: #999; font-size: 12px; }
</style>
