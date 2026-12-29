<script setup lang="tsx">
import { pausePdf, resumePdf, deletePdf } from '../../../pdfTasks.ts'
import { computed, defineComponent, nextTick, PropType, ref, watchEffect } from 'vue'
import { showError } from '../../../errors.ts'
import { SelectionArea } from '@viselect/vue'
import { DropdownOption, NButton, NDropdown, NIcon, NProgress, ProgressProps, useDialog } from 'naive-ui'
import {
  PhPause,
  PhChecks,
  PhTrash,
  PhCaretRight,
  PhCloudArrowDown,
  PhClock,
  PhWarningCircle,
  PhCircleNotch,
  PhFolderOpen,
} from '@phosphor-icons/vue'
import { commands } from '../../../bindings.ts'
import { useMarqueeSelection } from '../../../marqueeSelection.ts'
import { useStore } from '../../../store.ts'
import { ExportProgressData, ProgressData } from '../../../types.ts'
import IconButton from '../../../components/IconButton.vue'
import { useI18n } from '../../../i18n.ts'

/// finished=false 是「未完成」页签，true 是「已完成」
/// 下载项和导出项共用这一个列表：勾选、右键菜单、双击暂停/继续都是共通的
const props = defineProps<{ finished: boolean; query: string; failedOnly: boolean }>()

const store = useStore()
const { t } = useI18n()
const dialog = useDialog()

/// 选中集合的 key：下载项用 d:章节id，导出项用 e:uuid
function downloadKey(chapterId: number) {
  return `d:${chapterId}`
}
function exportKey(uuid: string) {
  return `e:${uuid}`
}

const term = computed(() => props.query.trim().toLowerCase())
function matches(...parts: (string | number | undefined)[]) {
  return (
    !term.value ||
    parts.some((part) =>
      String(part ?? '')
        .toLowerCase()
        .includes(term.value),
    )
  )
}
const downloadItems = computed(() =>
  Array.from(store.progresses.entries())
    .filter(
      ([, p]) =>
        (p.state === 'Completed') === props.finished &&
        (!props.failedOnly || p.state === 'Failed') &&
        matches(p.comic.name, p.comic.id, p.chapterInfo.chapterTitle),
    )
    .sort((a, b) => b[1].totalImgCount - a[1].totalImgCount),
)
const exportItems = computed(() =>
  Array.from(store.exportProgresses.entries())
    .filter(
      ([, p]) =>
        (p.state === 'End') === props.finished &&
        (!props.failedOnly || p.state === 'Error') &&
        matches(p.comicTitle, p.comicId, p.exportType),
    )
    .sort((a, b) => b[1].total - a[1].total),
)

const expanded = ref(new Set<string>())
function toggleGroup(key: string) {
  if (expanded.value.has(key)) expanded.value.delete(key)
  else expanded.value.add(key)
}
const groups = computed(() => {
  type Group = {
    name: string
    downloads: typeof downloadItems.value
    exports: typeof exportItems.value
    total: number
    done: number
    failed: number
    percentage: number
  }
  const map = new Map<string, Group>()
  function group(key: string, name: string) {
    if (!map.has(key)) map.set(key, { name, downloads: [], exports: [], total: 0, done: 0, failed: 0, percentage: 0 })
    return map.get(key)!
  }
  for (const item of downloadItems.value) {
    const p = item[1]
    group(String(p.comic.id), p.comic.name).downloads.push(item)
  }
  for (const item of exportItems.value) {
    const p = item[1]
    group(String(p.comicId ?? 'export:' + p.comicTitle), p.comicTitle).exports.push(item)
  }
  const finished = new Map<string, number>()
  if (!props.finished && !props.failedOnly && !term.value) {
    const add = (key: string) => finished.set(key, (finished.get(key) ?? 0) + 1)
    for (const p of store.progresses.values()) if (p.state === 'Completed') add(String(p.comic.id))
    for (const p of store.exportProgresses.values())
      if (p.state === 'End') add(String(p.comicId ?? 'export:' + p.comicTitle))
  }
  for (const [key, g] of map) {
    const rows = [...g.downloads.map(([, p]) => p), ...g.exports.map(([, p]) => p)]
    const completed = finished.get(key) ?? 0
    g.total = rows.length + completed
    g.done = completed + rows.filter((p) => p.state === 'Completed' || p.state === 'End').length
    g.failed = rows.filter((p) => p.state === 'Failed' || p.state === 'Error').length
    g.percentage = Math.round(
      rows.reduce(
        (sum, p) => sum + (p.state === 'Completed' || p.state === 'End' ? 100 : p.percentage),
        completed * 100,
      ) / g.total,
    )
  }
  return map
})
const itemCount = computed(() => downloadItems.value.length + exportItems.value.length)

const { selectedIds, selectionOptions, updateSelectedIds, unselectAll } = useMarqueeSelection<string>({
  boundary: '.progresses-selection-container',
  parse: (raw) => raw,
})

watchEffect(() => {
  // 只保留还在列表里的项
  const alive = new Set<string>([
    ...downloadItems.value.map(([chapterId]) => downloadKey(chapterId)),
    ...exportItems.value.map(([uuid]) => exportKey(uuid)),
  ])
  for (const key of selectedIds.value) {
    if (!alive.has(key)) {
      selectedIds.value.delete(key)
    }
  }
})

/// 选中的下载章节 id
function selectedChapterIds(): number[] {
  return Array.from(selectedIds.value)
    .filter((key) => key.startsWith('d:'))
    .map((key) => Number(key.slice(2)))
}
/// 选中的导出任务 uuid
function selectedUuids(): string[] {
  return Array.from(selectedIds.value)
    .filter((key) => key.startsWith('e:'))
    .map((key) => key.slice(2))
}

/// 继续：下载和导出都会被继续（被暂停的那一章重新来，已完成的跳过）
async function resumeSelected() {
  for (const chapterId of selectedChapterIds()) {
    const state = store.progresses.get(chapterId)?.state
    if (state !== 'Paused' && state !== 'Failed') continue
    const result = await commands.resumeDownloadTask(chapterId)
    if (result.status === 'error') {
      showError(result.error)
    }
  }
  for (const uuid of selectedUuids()) {
    if (store.exportProgresses.get(uuid)?.exportType === 'pdf') {
      resumePdf(uuid)
      continue
    }
    const state = store.exportProgresses.get(uuid)?.state
    if (state !== 'Paused' && state !== 'Error') continue
    const result = await commands.resumeExportTask(uuid)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
    }
  }
}

/// 暂停：已经完成 / 失败的下载项不处理
async function pauseSelected() {
  for (const chapterId of selectedChapterIds()) {
    const progressData = store.progresses.get(chapterId)
    if (progressData === undefined) {
      continue
    }
    const { state } = progressData
    if (state !== 'Pending' && state !== 'Downloading') {
      continue
    }
    const result = await commands.pauseDownloadTask(chapterId)
    if (result.status === 'error') {
      showError(result.error)
    }
  }
  for (const uuid of selectedUuids()) {
    if (store.exportProgresses.get(uuid)?.exportType === 'pdf') {
      pausePdf(uuid)
      continue
    }
    if (store.exportProgresses.get(uuid)?.state !== 'Processing') continue
    const result = await commands.pauseExportTask(uuid)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
    }
  }
}

/// 删除任务（deleteFiles 为 true 时连磁盘上的文件夹一起删）
async function deleteSelected(deleteFiles: boolean, chapterIds = selectedChapterIds(), uuids = selectedUuids()) {
  if (chapterIds.length === 0 && uuids.length === 0) {
    return
  }

  for (const chapterId of chapterIds) {
    const result = await commands.deleteDownloadTask(chapterId, deleteFiles)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
    }
  }
  for (const uuid of uuids) {
    const row = store.exportProgresses.get(uuid)
    if (row?.exportType === 'pdf') {
      if (!deleteFiles) deletePdf(uuid)
      continue
    }
    const result = await commands.deleteExportTask(uuid, deleteFiles)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
    }
  }
}

/// 删文件是不可恢复的操作，先确认一下
function confirmDeleteSelectedAndFiles() {
  const chapters = selectedChapterIds()
  const exports = selectedUuids().filter(uuid => store.exportProgresses.get(uuid)?.exportType !== 'pdf')
  const count = chapters.length + exports.length
  if (count === 0) {
    return
  }

  dialog.warning({
    title: t('progressList.deleteTaskFiles'),
    content: t('progressList.deleteFilesContent', { count }),
    positiveText: t('progressList.delete'),
    negativeText: t('common.cancel'),
    onPositiveClick: async () => {
      await deleteSelected(true, chapters, exports)
    },
  })
}

/// 双击一条：下载项切换暂停/继续，导出项同理
const pending = new Set<string>()
async function toggleItem(key: string) {
  if (pending.has(key)) return
  pending.add(key)
  try {
    await changeState(key)
  } finally {
    pending.delete(key)
  }
}
async function changeState(key: string) {
  if (key.startsWith('d:')) {
    const chapterId = Number(key.slice(2))
    const progressData = store.progresses.get(chapterId)
    if (progressData === undefined) {
      return
    }
    const result =
      progressData.state === 'Paused' || progressData.state === 'Failed'
        ? await commands.resumeDownloadTask(chapterId)
        : progressData.state !== 'Completed'
          ? await commands.pauseDownloadTask(chapterId)
          : undefined
    if (result !== undefined && result.status === 'error') {
      showError(result.error)
    }
    return
  }

  const uuid = key.slice(2)
  const exportProgress = store.exportProgresses.get(uuid)
  if (exportProgress === undefined || exportProgress.state === 'End') {
    return
  }
  if (exportProgress.exportType === 'pdf') {
    if (exportProgress.state === 'Processing') pausePdf(uuid)
    else resumePdf(uuid)
    return
  }
  const result =
    exportProgress.state === 'Paused' || exportProgress.state === 'Error'
      ? await commands.resumeExportTask(uuid)
      : await commands.pauseExportTask(uuid)
  if (result.status === 'error') {
    console.error(result.error)
    showError(result.error)
  }
}

/// 右键点一条：不在选区里就先只选中它
function selectOnly(key: string) {
  if (selectedIds.value.has(key)) {
    return
  }
  selectedIds.value.clear()
  selectedIds.value.add(key)
}

const dropdownX = ref<number>(0)
const dropdownY = ref<number>(0)
const dropdownShowing = ref<boolean>(false)
const dropdownOptions = computed<DropdownOption[]>(() => [
  {
    label: t('chapterExport.selectAll'),
    key: 'select-all',
    icon: () => (
      <NIcon size="20">
        <PhChecks />
      </NIcon>
    ),
    props: {
      onClick: () => {
        for (const [chapterId] of downloadItems.value) {
          selectedIds.value.add(downloadKey(chapterId))
        }
        for (const [uuid] of exportItems.value) {
          selectedIds.value.add(exportKey(uuid))
        }
        dropdownShowing.value = false
      },
    },
  },
  {
    label: t('progressList.resume'),
    key: 'resume',
    icon: () => (
      <NIcon size="20">
        <PhCaretRight />
      </NIcon>
    ),
    props: {
      onClick: () => {
        void resumeSelected()
        dropdownShowing.value = false
      },
    },
  },
  {
    label: t('progressList.pause'),
    key: 'pause',
    icon: () => (
      <NIcon size="20">
        <PhPause />
      </NIcon>
    ),
    props: {
      onClick: () => {
        void pauseSelected()
        dropdownShowing.value = false
      },
    },
  },
  {
    label: t('progressList.deleteTask'),
    key: 'delete-task',
    icon: () => (
      <NIcon size="20">
        <PhTrash />
      </NIcon>
    ),
    props: {
      onClick: () => {
        void deleteSelected(false)
        dropdownShowing.value = false
      },
    },
  },
  {
    label: t('progressList.deleteTaskFiles'),
    key: 'delete-task-and-files',
    icon: () => (
      <NIcon size="20">
        <PhTrash />
      </NIcon>
    ),
    props: {
      onClick: () => {
        confirmDeleteSelectedAndFiles()
        dropdownShowing.value = false
      },
    },
  },
])

function selectGroup(key: string, e: MouseEvent) {
  const group = groups.value.get(key)
  if (!group) return
  selectedIds.value.clear()
  for (const [id] of group.downloads) selectedIds.value.add(downloadKey(id))
  for (const [uuid] of group.exports) selectedIds.value.add(exportKey(uuid))
  void showDropdown(e)
}
async function showDropdown(e: MouseEvent) {
  dropdownShowing.value = false
  await nextTick()
  dropdownShowing.value = true
  dropdownX.value = e.clientX
  dropdownY.value = e.clientY
}

/// 下载项卡片（原来的 UncompletedProgress）
const DownloadProgressCard = defineComponent({
  name: 'DownloadProgressCard',
  props: {
    dataKey: { type: String, required: true },
    selected: { type: Boolean, required: true },
    p: { type: Object as PropType<ProgressData>, required: true },
  },
  emits: ['pick', 'toggle'],
  setup(props, { emit }) {
    const progressStatus = computed<ProgressProps['status']>(() => {
      if (props.p.state === 'Completed') {
        return 'success'
      } else if (props.p.state === 'Paused') {
        return 'warning'
      } else if (props.p.state === 'Failed') {
        return 'error'
      } else {
        return 'default'
      }
    })

    const colorClass = computed<string>(() => {
      if (props.p.state === 'Downloading') {
        return 'text-blue-500'
      } else if (props.p.state === 'Pending') {
        return 'text-gray-500'
      } else if (props.p.state === 'Paused') {
        return 'text-yellow-500'
      } else if (props.p.state === 'Failed') {
        return 'text-red-500'
      } else if (props.p.state === 'Completed') {
        return 'text-green-500'
      }

      return ''
    })

    const ProgressContent = () => {
      if (Number.isNaN(props.p.percentage)) {
        return <div class="ml-auto">{props.p.indicator}</div>
      }

      return (
        <NProgress
          class={colorClass.value}
          status={progressStatus.value}
          percentage={props.p.percentage}
          processing={props.p.state === 'Downloading'}>
          {props.p.indicator}
        </NProgress>
      )
    }

    return () => (
      <div
        data-key={props.dataKey}
        class={['selectable p-3 mb-2 rounded-lg', props.selected ? 'selected shadow-md' : 'hover:bg-gray-1']}
        onContextmenu={() => emit('pick')}
        onDblclick={(event: MouseEvent) => {
          if (!(event.target as Element).closest('button')) emit('toggle')
        }}>
        <div class="flex items-center gap-2">
          <div class="grid grid-cols-[minmax(0,1fr)_minmax(0,1fr)] min-w-0 gap-2 flex-1">
            <div class="text-ellipsis whitespace-nowrap overflow-hidden" title={props.p.comic.name}>
              {props.p.comic.name}
            </div>
            <div class="text-ellipsis whitespace-nowrap overflow-hidden" title={props.p.chapterInfo.chapterTitle}>
              {props.p.chapterInfo.chapterTitle}
            </div>
          </div>
          <span class="shrink-0 rounded bg-gray-2 px-1 text-xs text-gray-6">{t('progressList.badgeDownload')}</span>
          {(props.p.state === 'Failed' || props.p.state === 'Paused') && (
            <NButton
              size="tiny"
              secondary
              type="primary"
              onClick={(event: MouseEvent) => {
                event.stopPropagation()
                if (event.detail < 2) emit('toggle')
              }}>
              {props.p.state === 'Paused' ? t('progressList.resume') : t('common.retry')}
            </NButton>
          )}
        </div>
        <div class={`flex items-center mt-1 ${colorClass.value}`}>
          <NIcon class={[colorClass.value, 'mr-2']} size={20}>
            {props.p.state === 'Downloading' && <PhCloudArrowDown />}
            {props.p.state === 'Pending' && <PhClock />}
            {props.p.state === 'Paused' && <PhPause />}
            {props.p.state === 'Failed' && <PhWarningCircle />}
          </NIcon>
          <ProgressContent />
        </div>
      </div>
    )
  },
})

/// 导出项卡片（原来的 ExportProgress）
const ExportProgressCard = defineComponent({
  name: 'ExportProgressCard',
  props: {
    dataKey: { type: String, required: true },
    selected: { type: Boolean, required: true },
    p: { type: Object as PropType<ExportProgressData>, required: true },
  },
  emits: ['pick', 'toggle'],
  setup(props, { emit }) {
    async function showChapterExportDirInFileManager() {
      if (props.p.chapterExportDir === undefined) {
        return
      }

      const result = await commands.showPathInFileManager(props.p.chapterExportDir)
      if (result.status === 'error') {
        showError(result.error)
      }
    }

    return () => (
      <div
        data-key={props.dataKey}
        class={[
          'selectable flex flex-col border border-solid rounded-md border-gray-2 p-2 mb-2',
          props.selected ? 'selected shadow-md' : 'hover:bg-gray-1',
        ]}
        onContextmenu={() => emit('pick')}
        onDblclick={(event: MouseEvent) => {
          if (!(event.target as Element).closest('button')) emit('toggle')
        }}>
        <div class="flex items-center gap-2">
          <div class="text-ellipsis whitespace-nowrap overflow-hidden flex-1" title={props.p.comicTitle}>
            {props.p.comicTitle}
          </div>
          <span class="shrink-0 rounded bg-blue-1 px-1 text-xs text-blue-6">{props.p.exportType === 'pdf' ? 'PDF' : t('progressList.badgeExport')}</span>
          {(props.p.state === 'Error' || props.p.state === 'Paused') && (
            <NButton
              size="tiny"
              secondary
              type="primary"
              onClick={(event: MouseEvent) => {
                event.stopPropagation()
                if (event.detail < 2) emit('toggle')
              }}>
              {props.p.state === 'Paused' ? t('progressList.resume') : t('common.retry')}
            </NButton>
          )}
        </div>

        {props.p.state === 'Processing' && (
          <div class="flex">
            <NIcon class="text-blue-5 mr-2" size={20}>
              <PhCircleNotch class="animate-spin" />
            </NIcon>
            <NProgress class="text-blue-5" percentage={props.p.percentage} processing>
              {props.p.indicator}
            </NProgress>
          </div>
        )}
        {props.p.state === 'Paused' && (
          <div class="flex items-center">
            <NIcon class="text-yellow-5 mr-2" size={20}>
              <PhPause />
            </NIcon>
            <div class="ml-auto text-yellow-6">{props.p.indicator}</div>
          </div>
        )}
        {props.p.state === 'Error' && (
          <NProgress class="text-red-5" status="error" percentage={props.p.percentage}>
            {props.p.indicator}
          </NProgress>
        )}
        {props.p.state === 'End' && (
          <div class="text-green-5 flex items-center ml-auto">
            <span>{props.p.indicator}</span>
          </div>
        )}
        {props.p.chapterExportDir !== undefined && (
          <IconButton class="ml-auto" title={t('comic.openExportDir')} onClick={showChapterExportDirInFileManager}>
            <PhFolderOpen size={24} />
          </IconButton>
        )}
      </div>
    )
  },
})
</script>

<template>
  <div class="progresses-selection-container h-full flex flex-col px-2" @contextmenu="showDropdown">
    <SelectionArea :options="selectionOptions" @move="updateSelectedIds" @start="unselectAll" />
    <div v-if="itemCount === 0" class="select-none py-8 text-center text-sm text-gray-500">
      {{
        term || failedOnly
          ? t('desktop.noMatches')
          : finished
            ? t('progressList.noFinished')
            : t('progressList.noRunning')
      }}
    </div>
    <div class="h-full select-none">
      <template v-for="[key, group] in groups" :key="key">
        <button
          v-if="group.total > 1"
          class="task-group"
          :aria-expanded="expanded.has(key)"
          @contextmenu.stop.prevent="selectGroup(key, $event)"
          @click.stop="toggleGroup(key)">
          <span>{{ expanded.has(key) ? '▾' : '▸' }}</span>
          <strong class="flex-1 truncate text-left">{{ group.name }}</strong>
          <span v-if="group.failed" class="text-red-5">{{ t('desktop.failedOnly') }} {{ group.failed }}</span>
          <span>{{ group.done }} / {{ group.total }}</span>
          <progress :value="group.percentage" max="100" />
          {{ group.percentage }}%
        </button>
        <template v-if="group.total === 1 || expanded.has(key)">
          <DownloadProgressCard
            v-for="[chapterId, p] in group.downloads"
            :key="downloadKey(chapterId)"
            :data-key="downloadKey(chapterId)"
            :p="p"
            :selected="selectedIds.has(downloadKey(chapterId))"
            @pick="selectOnly(downloadKey(chapterId))"
            @toggle="toggleItem(downloadKey(chapterId))" />
          <ExportProgressCard
            v-for="[uuid, p] in group.exports"
            :key="exportKey(uuid)"
            :data-key="exportKey(uuid)"
            :p="p"
            :selected="selectedIds.has(exportKey(uuid))"
            @pick="selectOnly(exportKey(uuid))"
            @toggle="toggleItem(exportKey(uuid))" />
        </template>
      </template>
    </div>
    <n-dropdown
      placement="bottom-start"
      trigger="manual"
      :x="dropdownX"
      :y="dropdownY"
      :options="dropdownOptions"
      :show="dropdownShowing"
      :on-clickoutside="() => (dropdownShowing = false)" />
  </div>
</template>

<style scoped>
.progresses-selection-container {
  @apply select-none overflow-auto;
}

.progresses-selection-container .selected {
  @apply bg-[rgb(204,232,255)];
}

:global(.selection-area) {
  @apply bg-[rgba(46,115,252,0.5)];
}
</style>

<style scoped>
.task-group {
  display: flex;
  width: 100%;
  align-items: center;
  gap: 10px;
  font: inherit;
  border: 0;
  border-radius: 10px;
  padding: 14px 10px;
  background: #f7f7f8;
  cursor: pointer;
  margin: 5px 0;
}
.task-group progress {
  width: 80px;
  height: 6px;
  accent-color: #f78020;
}
</style>
