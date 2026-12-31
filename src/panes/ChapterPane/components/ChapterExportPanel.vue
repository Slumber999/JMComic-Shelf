<script setup lang="tsx">
import { enqueuePdf } from '../../../pdfTasks.ts'
import { SelectionArea } from '@viselect/vue'
import ExportActions from '../../../components/ExportActions.vue'
import { showError } from '../../../errors.ts'
import { computed, PropType, ref } from 'vue'
import { ChapterInfo, commands } from '../../../bindings.ts'
import { useStore } from '../../../store.ts'
import { useI18n } from '../../../i18n.ts'
import { NButton, NDropdown, NIcon, NPopover, NRadioButton, NRadioGroup, useMessage } from 'naive-ui'
import { ChapterPaneMode } from '../ChapterPane.vue'
import { PhPalette } from '@phosphor-icons/vue'
import { isDownloadedChapter, useChapterCheckbox } from '../useChapterCheckbox.ts'

const store = useStore()
const { t } = useI18n()
const message = useMessage()

// 注意：这个组件的脚本块是 tsx，props 只能用运行时对象写法：
// 泛型写法里的尖括号会被 vue-jsx 当成 JSX 标签，导致整个模块 transform 失败。
const props = defineProps({
  reload: { type: Function as PropType<() => void>, required: true },
})

const chapterPaneMode = defineModel<ChapterPaneMode>('chapterPaneMode', { required: true })

const exportingChapterIds = ref<Set<number>>(new Set())

/// 正在导出的章节
function isExportingChapter(chapter: ChapterInfo) {
  return exportingChapterIds.value.has(chapter.chapterId)
}

// 可选条件：正在下载 / 正在导出的不行；没下载的也可以选（cbz 支持免下载直出）
const {
  chapterInfos,
  checkedIds,
  selectionOptions,
  updateSelectedIds,
  unselectAll,
  clearCheckedAndSelected,
  isChapterSelectable,
  dropdownX,
  dropdownY,
  dropdownShowing,
  dropdownOptions,
  showDropdown,
  ChapterCheckbox,
} = useChapterCheckbox({
  boundary: '.chapter-export-pane-selection-container',
  isExcludedFromSelection: isExportingChapter,
  checkboxStateClass: (chapter, isDownloadingChapter) => ({
    downloading: isDownloadingChapter(chapter),
    pdfExported: chapter.isPdfExported && !chapter.isCbzExported,
    cbzExported: chapter.isCbzExported && !chapter.isPdfExported,
    exportedBoth: chapter.isPdfExported && chapter.isCbzExported,
  }),
  onComicChanged: () => exportingChapterIds.value.clear(),
})

/// 勾选且当前可选的章节：正在下载 / 正在导出的不算
const single = computed(() => chapterInfos.value.length === 1)
function checkedSelectableChapters(): ChapterInfo[] {
  return chapterInfos.value.filter(
    (chapter) => isChapterSelectable(chapter) && (single.value || checkedIds.value.has(chapter.chapterId)),
  )
}

async function exportPdf() {
  if (store.pickedComic === undefined) {
    return
  }

  const checked = checkedSelectableChapters()
  if (!checked.length) return
  message.info(t('exportProgress.pdfQueued'))
  const chapterIds = checked.map((chapter) => chapter.chapterId)

  chapterIds.forEach((id) => exportingChapterIds.value.add(id))

  const comic = store.pickedComic
  const result =
    comic.isDownloaded === false && comic.comicDownloadDir
      ? await enqueuePdf(comic, { source: 'ExportDir', ids: chapterIds, split: true })
      : await enqueuePdf(comic, { ids: chapterIds })
  if (result.status === 'error') {
    showError(result.error)
    chapterIds.forEach((id) => exportingChapterIds.value.delete(id))
    return
  }

  clearCheckedAndSelected()
  exportingChapterIds.value.clear()
}

async function exportCbz() {
  if (store.pickedComic === undefined) {
    return
  }

  const checked = checkedSelectableChapters()
  if (checked.length === 0) {
    return
  }

  // 已下载的用本地图片导出；还没下载的直接免下载直出（不落下载目录）
  message.info(t('mobile.exportStarted'))
  const downloadedIds = checked.filter(isDownloadedChapter).map((chapter) => chapter.chapterId)
  const directIds = checked.filter((chapter) => !isDownloadedChapter(chapter)).map((chapter) => chapter.chapterId)

  checked.forEach((chapter) => exportingChapterIds.value.add(chapter.chapterId))

  if (downloadedIds.length > 0) {
    const result = await commands.exportCbzChapters(store.pickedComic, downloadedIds)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
      downloadedIds.forEach((id) => exportingChapterIds.value.delete(id))
    }
  }

  if (directIds.length > 0) {
    const result = await commands.exportCbzChaptersWithoutDownload(store.pickedComic, directIds)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
      directIds.forEach((id) => exportingChapterIds.value.delete(id))
    }
  }

  clearCheckedAndSelected()
  exportingChapterIds.value.clear()
}
const canExport = computed(() => checkedSelectableChapters().length > 0)
defineExpose({ canExport, exportCbz, exportPdf })
</script>

<template>
  <div v-if="store.pickedComic !== undefined" class="flex flex-col overflow-auto">
    <div class="flex items-center select-none pt-2 gap-1 px-2">
      <template v-if="!single">
        <n-radio-group v-model:value="chapterPaneMode" size="small">
          <n-radio-button value="download">{{ t('chapterExport.tabDownload') }}</n-radio-button>
          <n-radio-button value="export">{{ t('chapterExport.tabExport') }}</n-radio-button>
        </n-radio-group>
        <n-popover placement="bottom" trigger="hover" raw>
          <template #trigger>
            <n-icon class="ml-1 cursor-help" size="22"><PhPalette /></n-icon>
          </template>
          <div class="flex flex-col gap-1 text-xs leading-5 bg-white p-2 rounded-lg">
            <div class="flex items-center gap-2">
              <span class="h-3.5 w-3.5 shrink-0 rounded border border-solid border-orange bg-orange-1" />
              <span>{{ t('chapterExport.legendPdf') }}</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="h-3.5 w-3.5 shrink-0 rounded border border-solid border-fuchsia bg-fuchsia-1" />
              <span>{{ t('chapterExport.legendCbz') }}</span>
            </div>
            <div class="flex items-center gap-2">
              <span class="h-3.5 w-3.5 shrink-0 rounded border border-solid border-indigo bg-indigo-2" />
              <span>{{ t('chapterExport.legendBoth') }}</span>
            </div>
            <div class="border-t border-gray-2 pt-1 text-gray-500">
              {{ t('chapterExport.legendHint') }}
            </div>
          </div>
        </n-popover>
        <n-button class="ml-auto" size="small" @click="props.reload">{{ t('common.refresh') }}</n-button>
      </template>
      <ExportActions :disabled="!canExport" @cbz="exportCbz" @pdf="exportPdf" />
    </div>

    <template v-if="!single">
      <SelectionArea
        ref="selectionAreaRef"
        :options="selectionOptions"
        @move="updateSelectedIds"
        @start="unselectAll" />

      <div
        class="chapter-export-pane-selection-container box-border p-2 overflow-auto h-full"
        @contextmenu="showDropdown">
        <div class="grid grid-cols-3 gap-1.5 w-full">
          <ChapterCheckbox
            v-for="(chapter, index) in chapterInfos"
            :key="chapter.chapterId"
            :chapter="chapter"
            :index="index" />
        </div>
      </div>

      <n-dropdown
        placement="bottom-start"
        trigger="manual"
        :x="dropdownX"
        :y="dropdownY"
        :options="dropdownOptions"
        :show="dropdownShowing"
        :on-clickoutside="() => (dropdownShowing = false)" />
    </template>
  </div>
</template>

<style scoped>
.chapter-export-pane-selection-container {
  @apply select-none overflow-auto;
}

.chapter-export-pane-selection-container .pdfExported {
  @apply bg-orange-1;
}

.chapter-export-pane-selection-container .cbzExported {
  @apply bg-fuchsia-1;
}

.chapter-export-pane-selection-container .exportedBoth {
  @apply bg-indigo-2;
}

.chapter-export-pane-selection-container .selected {
  @apply bg-[rgb(204,232,255)] !important;
}

.chapter-export-pane-selection-container .downloading {
  @apply bg-[rgba(114,46,209,0.16)];
}

:deep(.n-checkbox__label) {
  @apply overflow-hidden whitespace-nowrap text-ellipsis;
}

:global(.selection-area) {
  @apply bg-[rgba(46,115,252,0.5)];
}
</style>
