<script setup lang="ts">
import { computed } from 'vue'
import { useStore } from '../store.ts'
import { useI18n } from '../i18n.ts'
import { useTagLibrary } from '../search/useFavoriteTags.ts'
import { splitAuthorNames } from '../authorNames.ts'

const { t } = useI18n()

const props = withDefaults(
  defineProps<{
    author: string | string[]
    prefix?: boolean
    ctrlSelects?: boolean
    /// 作者属于小说时跳小说页搜索，其余（漫画）跳搜索页
    target?: 'comic' | 'novel'
  }>(),
  { prefix: true, ctrlSelects: false, target: 'comic' },
)

const store = useStore()
const tagLibrary = useTagLibrary()

/// 作者字段可能是字符串（多个作者用 / 或 , 隔开）也可能是数组，统一拆成单个作者名
const authors = computed(() => splitAuthorNames(props.author))

function searchAuthor(name: string, event: MouseEvent) {
  if (props.ctrlSelects && (event.ctrlKey || event.metaKey)) {
    return
  }
  event.stopPropagation()
  if (props.target === 'novel') {
    store.searchNovelsByKeyword(name)
    return
  }
  store.searchByKeyword(name)
}
</script>

<template>
  <span>
    <template v-if="prefix">{{ t('author.prefix') }}</template>
    <template v-for="(name, index) in authors" :key="name">
      <span
        class="cursor-pointer transition-colors duration-200 hover:text-blue-5"
        :title="t('author.searchTitle', { name })"
        @contextmenu="target === 'comic' && tagLibrary.openQuick(name, $event)"
        @click="(event) => searchAuthor(name, event)">
        {{ name }}
      </span>
      <template v-if="index < authors.length - 1"> / </template>
    </template>
  </span>
</template>
