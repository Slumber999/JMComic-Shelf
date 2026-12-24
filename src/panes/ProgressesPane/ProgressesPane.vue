<script setup lang="ts">
import { eventListeners } from '../../eventListeners.ts'
import { showError } from '../../errors.ts'
import { downloadProgress, updateDownload } from '../../downloadProgress.ts'
import { onMounted, onUnmounted, ref, watch } from 'vue'
import { CommandError, Result, commands, events } from '../../bindings.ts'
import { PhFolderOpen, PhX } from '@phosphor-icons/vue'
import { useStore } from '../../store.ts'
import ProgressList from './components/ProgressList.vue'
import { ProgressData } from '../../types.ts'
import { startExportProgressListeners } from '../../exportProgress.ts'
import { NButton, NIcon, NInput, NCheckbox, NTabPane, NTabs } from 'naive-ui'
import { useI18n } from '../../i18n.ts'

const store = useStore()
const { t } = useI18n()

const downloadSpeed = ref<string>('')
const query = ref('')
const failedOnly = ref(false)
const emit = defineEmits<{ close: [] }>()
watch(
  () => store.progressesPaneTabName,
  () => {
    failedOnly.value = false
  },
)

const listeners = eventListeners()
onMounted(() => {
  startExportProgressListeners(listeners)
  void listeners.add(
    events.downloadEvent.listen(async ({ payload: { event, data } }) => {
      if (event === 'Speed') {
        downloadSpeed.value = data.speed
      } else if (event === 'Sleeping') {
        const progressData = store.progresses.get(data.chapterId)
        if (progressData !== undefined) {
          progressData.indicator = t('progresses.resumeIn', { sec: data.remainingSec })
        }
      } else if (event === 'TaskCreate') {
        store.progresses.set(data.chapterInfo.chapterId, { ...data, ...downloadProgress(data) })
      } else if (event === 'TaskUpdate') {
        const { chapterId, state } = data

        const progressData = store.progresses.get(chapterId)
        if (progressData === undefined) {
          return
        }

        updateDownload(progressData, data)
        if (state === 'Completed') {
          progressData.chapterInfo.isDownloaded = true
          await syncPickedComic(progressData.comic.id)
          await syncComicInList(store.searchResult?.content, commands.getSyncedComicInSearch, progressData)
          await syncComicInList(store.getFavoriteResult?.list, commands.getSyncedComicInFavorite, progressData)
          await syncComicInList(store.getWeeklyResult?.list, commands.getSyncedComicInWeekly, progressData)
        }
      } else if (event === 'TaskDelete') {
        store.progresses.delete(data.chapterId)
      }
    }),
    commands.syncDownloadTasks,
  )
})

onUnmounted(listeners.stop)

async function syncPickedComic(comicId: number) {
  const comic = store.pickedComic
  if (comic?.id !== comicId) return
  const result = await commands.getSyncedComic(comic)
  if (result.status === 'error') {
    console.error(result.error)
    return
  }
  if (store.pickedComic === comic) Object.assign(comic, result.data)
}

/// 下载完成后同步列表里同一本的状态：列表里没有就不发请求，拿到了就合回原对象
async function syncComicInList<T extends { id: number }>(
  list: T[] | undefined,
  sync: (comic: T) => Promise<Result<T, CommandError>>,
  progressData: ProgressData,
) {
  const comic = list?.find((item) => item.id === progressData.comic.id)
  if (comic === undefined) {
    return
  }
  const result = await sync(comic)
  if (result.status === 'error') {
    console.error(result.error)
    return
  }
  Object.assign(comic, result.data)
}

async function showDownloadDirInFileManager() {
  if (store.config === undefined) {
    return
  }
  const result = await commands.showPathInFileManager(store.config.downloadDir)
  if (result.status === 'error') {
    showError(result.error)
  }
}
</script>

<template>
  <div v-if="store.config !== undefined" class="flex flex-col flex-1 overflow-auto">
    <div class="flex items-center gap-2 px-2 pb-2 shrink-0">
      <strong class="text-sm whitespace-nowrap">{{ t('desktop.tasks') }}</strong>
      <n-input
        v-model:value="query"
        size="small"
        class="flex-1 min-w-0"
        clearable
        :placeholder="t('desktop.taskSearch')" />
      <n-checkbox v-if="store.progressesPaneTabName === 'uncompleted'" v-model:checked="failedOnly" size="small">
        {{ t('desktop.failedOnly') }} ({{ store.taskCounts.failed }})
      </n-checkbox>
      <n-button
        size="small"
        quaternary
        :title="store.config.downloadDir"
        :aria-label="t('settings.download.dir')"
        @click="showDownloadDirInFileManager">
        <n-icon size="19"><PhFolderOpen /></n-icon>
      </n-button>
      <n-button size="small" quaternary :title="t('desktop.close')" @click="emit('close')">
        <n-icon size="18"><PhX /></n-icon>
      </n-button>
    </div>
    <n-tabs class="flex-1 min-h-0 overflow-hidden" v-model:value="store.progressesPaneTabName" type="line" size="small">
      <n-tab-pane
        class="h-full p-0! overflow-auto"
        name="uncompleted"
        :tab="t('progresses.tabUncompleted') + ' · ' + store.taskCounts.unfinished">
        <ProgressList :finished="false" :query="query" :failed-only="failedOnly" />
      </n-tab-pane>
      <n-tab-pane
        class="h-full p-0! overflow-auto"
        name="completed"
        :tab="t('progresses.tabCompleted') + ' · ' + store.taskCounts.completed">
        <ProgressList :finished="true" :query="query" :failed-only="false" />
      </n-tab-pane>

      <template #suffix>
        <span class="whitespace-nowrap text-ellipsis overflow-hidden">{{ downloadSpeed }}</span>
      </template>
    </n-tabs>
  </div>
</template>
