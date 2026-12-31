<script setup lang="tsx">
import { SelectionArea } from '@viselect/vue'
import { computed, ref, PropType } from 'vue'
import { commands } from '../../../bindings.ts'
import { useStore } from '../../../store.ts'
import { ChapterPaneMode } from '../ChapterPane.vue'
import { useMessage, NButton, NDropdown, NRadioButton, NRadioGroup } from 'naive-ui'
import { useI18n } from '../../../i18n.ts'
import { isDownloadedChapter, useChapterCheckbox } from '../useChapterCheckbox.ts'

const store = useStore()
const { t } = useI18n()

// 注意：这个组件的脚本块是 tsx，props 只能用运行时对象写法：
// 泛型写法里的尖括号会被 vue-jsx 当成 JSX 标签，导致整个模块 transform 失败。
const props = defineProps({
  reload: { type: Function as PropType<() => void>, required: true },
})

const chapterPaneMode = defineModel<ChapterPaneMode>('chapterPaneMode', { required: true })

const {
  chapterInfos,
  checkedIds,
  selectionOptions,
  updateSelectedIds,
  unselectAll,
  isChapterSelectable,
  dropdownX,
  dropdownY,
  dropdownShowing,
  dropdownOptions,
  showDropdown,
  ChapterCheckbox,
} = useChapterCheckbox({
  boundary: '.chapter-download-pane-selection-container',
  isExcludedFromSelection: isDownloadedChapter,
  checkboxStateClass: (chapter, isDownloadingChapter) => ({
    downloaded: isDownloadedChapter(chapter),
    downloading: !isDownloadedChapter(chapter) && isDownloadingChapter(chapter),
  }),
})

const message = useMessage()
const submitting = ref(false)
const available = computed(() => chapterInfos.value.filter(isChapterSelectable))
const allChecked = computed(
  () => available.value.length > 0 && available.value.every((c) => checkedIds.value.has(c.chapterId)),
)

const single = computed(() => chapterInfos.value.length === 1)
const failed = computed(() => available.value.filter((c) => store.progresses.get(c.chapterId)?.state === 'Failed'))
const targets = computed(() =>
  checkedIds.value.size
    ? available.value.filter((c) => checkedIds.value.has(c.chapterId))
    : failed.value.length
      ? failed.value
      : available.value,
)
const actionLabel = computed(() => {
  const n = targets.value.length
  if (!n) {
    const done = chapterInfos.value.filter(isDownloadedChapter).length
    return done === chapterInfos.value.length
      ? t('desktop.allDone')
      : t('desktop.running') + ' ' + done + '/' + chapterInfos.value.length
  }
  if (checkedIds.value.size) return t('chapterDownload.downloadChecked') + ' (' + n + ')'
  if (failed.value.length) return t('common.retry') + ' (' + n + ')'
  if (single.value) return t('common.download')
  return n === chapterInfos.value.length ? t('comic.downloadAllChapters') : t('desktop.remaining', { count: n })
})
function toggleAll() {
  if (allChecked.value) checkedIds.value.clear()
  else for (const c of available.value) checkedIds.value.add(c.chapterId)
}

async function downloadCheckedChapters() {
  const comic = store.pickedComic
  if (!comic || submitting.value) return
  const ids = targets.value.map((c) => c.chapterId)
  if (!ids.length) return

  submitting.value = true
  try {
    const retry = ids.filter((id) => store.progresses.get(id)?.state === 'Failed')
    const rest = ids.filter((id) => !retry.includes(id))
    const failed = new Set(rest.length ? await commands.createDownloadTasks(comic, rest) : [])
    for (const id of retry) if ((await commands.resumeDownloadTask(id)).status === 'error') failed.add(id)
    if (store.pickedComic !== comic) return
    for (const id of ids) {
      if (!failed.has(id)) checkedIds.value.delete(id)
    }
    if (failed.size) message.warning(t('desktop.queueFailed', { count: failed.size }))
    else message.success(t('desktop.queued', { count: ids.length }))
  } catch (error) {
    console.error(error)
    message.error(t('desktop.queueFailed', { count: ids.length }))
  } finally {
    submitting.value = false
  }
}
const canDownload = computed(() => targets.value.length > 0 && !submitting.value)
defineExpose({ actionLabel, canDownload, downloadCheckedChapters })
</script>

<template>
  <div v-if="store.pickedComic !== undefined" class="flex flex-col overflow-auto">
    <div class="flex items-center flex-wrap select-none pt-2 gap-1 px-2">
      <template v-if="!single">
        <n-radio-group v-model:value="chapterPaneMode" size="small">
          <n-radio-button value="download">{{ t('chapterExport.tabDownload') }}</n-radio-button>
          <n-radio-button value="export">{{ t('chapterExport.tabExport') }}</n-radio-button>
        </n-radio-group>
        <n-button
          class="ml-auto"
          size="small"
          quaternary
          :disabled="!available.length || submitting"
          @click="toggleAll">
          {{ allChecked ? t('chapterExport.unselectAll') : t('chapterExport.selectAll') }}
        </n-button>
        <n-button size="small" :disabled="submitting" @click="props.reload">{{ t('common.refresh') }}</n-button>
      </template>
      <n-button
        size="small"
        type="primary"
        :disabled="!canDownload"
        :loading="submitting"
        @click="downloadCheckedChapters">
        {{ actionLabel }}
      </n-button>
    </div>

    <template v-if="!single">
      <SelectionArea
        ref="selectionAreaRef"
        :options="selectionOptions"
        @move="updateSelectedIds"
        @start="unselectAll" />

      <div
        class="chapter-download-pane-selection-container box-border p-2 overflow-auto h-full"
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
.chapter-download-pane-selection-container {
  @apply select-none overflow-auto;
}

.chapter-download-pane-selection-container .selected {
  @apply bg-[rgb(204,232,255)] !important;
}

.chapter-download-pane-selection-container .downloaded {
  @apply bg-[rgba(24,160,88,0.16)];
}

.chapter-download-pane-selection-container .downloading {
  @apply bg-[rgba(114,46,209,0.16)];
}

:deep(.n-checkbox__label) {
  @apply overflow-hidden whitespace-nowrap text-ellipsis;
}

:global(.selection-area) {
  @apply bg-[rgba(46,115,252,0.5)];
}
</style>
