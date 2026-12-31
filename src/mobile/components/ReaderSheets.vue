<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { PhCheck, PhX } from '@phosphor-icons/vue'
import type { ReaderChapter } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import { galleryEnabled } from '../useGalleryEnabled.ts'

defineProps<{
  chapters: ReaderChapter[]
  chapterIndex: number
  readChapters: ReadonlySet<number>
}>()
const emit = defineEmits<{ pick: [index: number]; collect: []; save: [] }>()
const chapterSheetShowing = defineModel<boolean>('catalog', { required: true })
const saveSheetShowing = defineModel<boolean>('saving', { required: true })
const { t } = useI18n()
const catalogListEl = ref<HTMLElement>()

// 打开目录时把当前章节滚到中间，长目录不用自己找
watch(chapterSheetShowing, (showing) => {
  if (!showing) return
  void nextTick(() => {
    const list = catalogListEl.value
    const current = list?.querySelector<HTMLElement>('.sheet-item.current')
    if (list === undefined || list === null || current === undefined || current === null) return
    list.scrollTop = current.getBoundingClientRect().top - list.getBoundingClientRect().top + list.scrollTop
  })
})
</script>

<template>
  <div v-if="chapterSheetShowing" class="sheet-mask" @pointerdown.self="chapterSheetShowing = false">
    <section class="sheet">
      <header class="sheet-head">
        <span>{{ t('mobile.readerCatalog') }}</span>
        <span class="sheet-count">{{ t('mobile.chapterCount', { count: chapters.length }) }}</span>
        <button class="sheet-close" type="button" :aria-label="t('mobile.back')" @click="chapterSheetShowing = false">
          <ph-x :size="20" />
        </button>
      </header>
      <div ref="catalogListEl" class="sheet-list">
        <button
          v-for="(chapter, index) in chapters"
          :key="chapter.token"
          class="sheet-item"
          :class="{ current: index === chapterIndex, read: readChapters.has(index) }"
          type="button"
          @click="emit('pick', index)">
          <span class="sheet-index">{{ index + 1 }}</span>
          <span class="sheet-title">{{ chapter.title }}</span>
          <ph-check v-if="readChapters.has(index)" class="chapter-read" :size="12" />
          <span v-if="chapter.downloaded" class="chapter-mark downloaded" :title="t('mobile.chapterDownloaded')" />
          <span v-if="chapter.exported" class="chapter-mark exported" :title="t('mobile.chapterExported')" />
          <span class="sheet-pages">
            {{ chapter.online && chapter.pageCount === 0 ? t('mobile.chapterOnline') : chapter.pageCount + 'P' }}
          </span>
        </button>
      </div>
    </section>
  </div>

  <!-- 长按漫画页：保存到系统相册 -->
  <div v-if="saveSheetShowing" class="sheet-mask" @pointerdown.self="saveSheetShowing = false">
    <section class="sheet">
      <header class="sheet-head">
        <span>{{ t('mobile.saveTitle') }}</span>
        <button
          class="sheet-close"
          type="button"
          :aria-label="t('mobile.back')"
          @click="saveSheetShowing = false">
          <ph-x :size="20" />
        </button>
      </header>
      <div class="sheet-list">
        <button v-if="galleryEnabled" class="sheet-item" type="button" @click="emit('collect')">
          <span class="sheet-title">{{ t('mobile.collectToGallery') }}</span>
        </button>
        <button class="sheet-item" type="button" @click="emit('save')">
          <span class="sheet-title">{{ t('mobile.saveToGallery') }}</span>
        </button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 60;
  display: flex;
  align-items: flex-end;
  background: rgb(0 0 0 / 45%);
}

.sheet {
  display: flex;
  flex-direction: column;
  width: 100%;
  max-height: 72%;
  padding-bottom: env(safe-area-inset-bottom);
  border-radius: 16px 16px 0 0;
  background: #fff;
  color: #222;
}

.sheet-count {
  margin-left: auto;
  margin-right: 8px;
  color: #999;
  font-size: 11px;
}

.chapter-read {
  flex: 0 0 auto;
  color: #ff7a00;
}

.sheet-item.read .sheet-index,
.sheet-item.read .sheet-title {
  color: #ff7a00;
}

.sheet-item.current .sheet-index,
.sheet-item.current .sheet-title {
  color: #d96200;
}

.sheet-head {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: space-between;
  padding: 10px 14px;
  border-bottom: 1px solid #f0f0f0;
  font-size: 15px;
  font-weight: 600;
}

.sheet-close {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 44px;
  height: 44px;
  border: none;
  border-radius: 50%;
  background: #fff;
  color: #333;
}

.sheet-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 4px 0;
}

.sheet-item {
  display: flex;
  align-items: center;
  gap: 10px;
  width: 100%;
  min-height: 48px;
  padding: 6px 14px;
  border: none;
  border-bottom: 1px solid #f6f6f6;
  background: none;
  color: inherit;
  text-align: left;
}

.sheet-item.current {
  background: #fff2e6;
  color: #d96200;
}

.sheet-index {
  flex: 0 0 auto;
  width: 34px;
  color: #aaa;
  font-size: 11px;
  text-align: right;
}

.sheet-title {
  flex: 1;
  overflow: hidden;
  font-size: 13px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.chapter-mark {
  flex: 0 0 auto;
  width: 8px;
  height: 8px;
  border-radius: 50%;
}

.chapter-mark.downloaded {
  background: #8ec9a9;
}

.chapter-mark.exported {
  background: #ff7a00;
}

.sheet-pages {
  flex: 0 0 auto;
  color: #aaa;
  font-size: 11px;
}
</style>
