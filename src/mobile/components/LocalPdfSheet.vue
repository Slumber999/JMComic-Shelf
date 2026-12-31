<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import type { Comic } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import ChapterChooseSheet from './ChapterChooseSheet.vue'

const { t } = useI18n()
type PdfChoice = { ids: number[]; split: boolean }
/// 多章漫画：选章节 + 合并/拆分，返回 undefined 表示取消
const pdfSheetShowing = ref(false)
const pdfSheetComic = ref<Comic | undefined>(undefined)
const pdfSheetDefault = ref<number[]>([])
const pdfSplitMode = ref(false)
let pdfSheetResolve: ((value: PdfChoice | undefined) => void) | undefined

/// 章节选择用详情页那套底部弹窗；多一个「合并/拆分」选择器
function pickPdfChapters(comic: Comic): Promise<PdfChoice | undefined> {
  const chapters = comic.chapterInfos
  if (chapters.length === 0) {
    return Promise.resolve({ ids: [], split: false })
  }
  if (chapters.length === 1) {
    return Promise.resolve({ ids: [chapters[0].chapterId], split: false })
  }

  pdfSheetComic.value = comic
  pdfSheetDefault.value = chapters.map((chapter) => chapter.chapterId)
  pdfSplitMode.value = false
  pdfSheetShowing.value = true
  return new Promise((resolve) => {
    pdfSheetResolve = resolve
  })
}

function finishPdfSheet(result: PdfChoice | undefined) {
  pdfSheetShowing.value = false
  pdfSheetResolve?.(result)
  pdfSheetResolve = undefined
}
watch(pdfSheetShowing, (showing) => {
  if (!showing) finishPdfSheet(undefined)
}, { flush: 'post' })
onBeforeUnmount(() => finishPdfSheet(undefined))

const pdfSheetChapters = computed(() =>
  (pdfSheetComic.value?.chapterInfos ?? []).map((chapter) => ({
    id: chapter.chapterId,
    title: chapter.chapterTitle,
    downloaded: chapter.isDownloaded === true,
  })),
)

function onPdfChaptersChosen(ids: number[]) {
  const split = pdfSplitMode.value
  finishPdfSheet({ ids, split })
}

defineExpose({ pickPdfChapters })
</script>

<template>
  <chapter-choose-sheet
    v-model:showing="pdfSheetShowing"
    mode="export"
    :chapters="pdfSheetChapters"
    :default-selected="pdfSheetDefault"
    :comic-name="pdfSheetComic?.name"
    @confirm="onPdfChaptersChosen">
    <template #extra>
      <div class="pdf-mode">
        <button
          type="button"
          :class="{ active: !pdfSplitMode }"
          @click="pdfSplitMode = false">
          {{ t('mobile.pdfMerge') }}
        </button>
        <button
          type="button"
          :class="{ active: pdfSplitMode }"
          @click="pdfSplitMode = true">
          {{ t('mobile.pdfSplit') }}
        </button>
      </div>
    </template>
  </chapter-choose-sheet>
</template>

<style scoped>
.pdf-mode {
  display: flex;
  gap: 8px;
}

.pdf-mode button {
  flex: 1;
  padding: 9px 0;
  border: 1px solid #eee;
  border-radius: 10px;
  background: #fff;
  color: #666;
  font-size: 13px;
}

.pdf-mode button.active {
  border-color: #ff7a00;
  background: #fff9f3;
  color: #d96200;
  font-weight: 600;
}
</style>
