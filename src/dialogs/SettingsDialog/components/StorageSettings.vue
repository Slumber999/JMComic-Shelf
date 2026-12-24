<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { showError } from '../../../errors.ts'
import { commands, LocalLibrarySource, StorageEntry, StorageStats } from '../../../bindings.ts'
import { NButton, NIcon, useDialog, useMessage } from 'naive-ui'
import { PhCaretDown, PhArrowClockwise, PhFolderOpen, PhTrash } from '@phosphor-icons/vue'
import { useI18n } from '../../../i18n.ts'
import { formatBytes } from '../../../formatBytes.ts'

import { useStore } from '../../../store.ts'
import StorageData from './StorageData.vue'

const { t } = useI18n()
const message = useMessage()

const stats = ref<StorageStats>()
const loading = ref(false)
const cleaning = ref<string>()

const dialog = useDialog()
const store = useStore()
const expanded = ref<LocalLibrarySource>()
const entries = ref<StorageEntry[]>([])
const reading = ref(false)
const limit = ref(40)
const directories = computed(
  () =>
    [
      { key: 'DownloadDir', title: t('settings.download.dir'), stat: stats.value?.download },
      { key: 'ExportDir', title: t('settings.export.dir'), stat: stats.value?.export },
    ] as const,
)

watch([expanded, stats], async ([source], _, onCleanup) => {
  entries.value = []
  limit.value = 40
  reading.value = !!source
  if (!source) return
  let stale = false
  onCleanup(() => {
    stale = true
  })
  try {
    const result = await commands.getStorageEntries(source)
    if (stale) return
    if (result.status === 'error') showError(result.error)
    else entries.value = result.data
  } catch (error) {
    if (!stale) message.error(String(error))
  } finally {
    if (!stale) reading.value = false
  }
})

type CleanResult = Awaited<ReturnType<typeof commands.cleanStorageLogs>>

const leftoverBytes = computed(() => (stats.value?.leftovers ?? []).reduce((sum, item) => sum + item.bytes, 0))

async function refresh() {
  if (loading.value) return
  loading.value = true
  try {
    const result = await commands.getStorageStats()
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    stats.value = result.data
  } catch (error) {
    message.error(String(error))
  } finally {
    loading.value = false
  }
}

async function openDir(path: string) {
  const result = await commands.showPathInFileManager(path)
  if (result.status === 'error') {
    showError(result.error)
  }
}

function handleCleanResult(result: CleanResult, what: string) {
  if (result.status === 'error') {
    showError(result.error)
    return
  }
  if (result.data === 0) {
    message.info(t('settings.storage.nothingToClean', { what }))
  } else {
    message.success(t('settings.storage.cleaned', { what, size: formatBytes(result.data) }))
  }
  void refresh()
}

/// 清理类操作共用一套：标记正在清理哪一项（按钮转圈、顺便防连点），结果交给 handleCleanResult
async function runClean(key: string, clean: () => Promise<CleanResult>, what: string) {
  if (cleaning.value || loading.value) return
  cleaning.value = key
  try {
    const result = await clean()
    if (result.status === 'ok' && key.startsWith('comic-')) store.localFilesRevision++
    handleCleanResult(result, what)
  } catch (error) {
    message.error(String(error))
  } finally {
    cleaning.value = undefined
  }
}

function cleanLeftovers() {
  void runClean('leftovers', () => commands.cleanStorageLeftovers(), t('settings.storage.leftovers'))
}

function cleanLogs() {
  void runClean('logs', () => commands.cleanStorageLogs(), t('settings.storage.oldLogs'))
}

async function deleteComic(entry: StorageEntry) {
  const comicId = entry.comicId
  const source = entry.source
  if (comicId === null || source === null) {
    return
  }
  await runClean(
    `comic-${comicId}-${source}`,
    () => commands.deleteLocalComic(comicId, source),
    t('settings.storage.comics'),
  )
}

function confirmClean(title: string, content: string, action: () => void) {
  dialog.warning({
    title,
    content,
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: action,
  })
}
function confirmDelete(entry: StorageEntry) {
  const kind = entry.source === 'DownloadDir' ? t('settings.storage.downloadFile') : t('settings.storage.exportFile')
  confirmClean(
    t('settings.storage.deleteConfirm', { name: entry.name, kind }),
    t('settings.storage.filesDeleted'),
    () => deleteComic(entry),
  )
}

const dataPanel = ref<InstanceType<typeof StorageData>>()
function refreshAll() {
  void refresh()
  void dataPanel.value?.refresh()
}
onMounted(refresh)
</script>

<template>
  <div class="storage">
    <div v-if="!stats" class="hint">
      <span v-if="loading">{{ t('settings.storage.counting') }}</span>
      <n-button v-else size="small" @click="refresh">{{ t('common.retry') }}</n-button>
    </div>
    <template v-else>
      <div v-for="dir in directories" :key="dir.key">
        <div v-if="dir.stat" class="row">
          <button
            class="toggle"
            :aria-expanded="expanded === dir.key"
            :title="dir.stat.path"
            @click="expanded = expanded === dir.key ? undefined : dir.key">
            <PhCaretDown :size="14" />
            <span>{{ dir.title }}</span>
            <strong>{{ formatBytes(dir.stat.bytes) }}</strong>
            <small>{{ t('settings.storage.comicCount', { count: dir.stat.count }) }}</small>
          </button>
          <button class="icon" :title="dir.stat.path" @click="openDir(dir.stat.path)">
            <PhFolderOpen :size="17" />
          </button>
        </div>
        <div v-if="expanded === dir.key" :key="dir.key" class="entries">
          <div v-if="reading || !entries.length" class="hint">
            {{ reading ? t('common.loading') : t('settings.storage.none') }}
          </div>
          <div v-for="entry in entries.slice(0, limit)" :key="entry.path" class="row">
            <button class="name" :title="entry.path" @click="openDir(entry.path)">{{ entry.name }}</button>
            <small>{{ formatBytes(entry.bytes) }}</small>
            <button
              class="icon delete"
              :disabled="!!cleaning || loading || entry.comicId == null || entry.source !== dir.key"
              :title="t('settings.storage.clean')"
              @click="confirmDelete(entry)">
              <PhTrash :size="15" />
            </button>
          </div>
          <n-button v-if="entries.length > limit" block quaternary size="small" @click="limit += 40">
            {{ t('common.loadMore') }}
          </n-button>
        </div>
      </div>
      <div class="row">
        <button class="label" :title="stats.logs.path" @click="openDir(stats.logs.path)">
          {{ t('settings.storage.logsLabel') }}
        </button>
        <strong>{{ formatBytes(stats.logs.bytes) }}</strong>
        <small>{{ t('settings.storage.fileCount', { count: stats.logs.count }) }}</small>
        <button
          class="icon delete"
          :disabled="!!cleaning || loading || !stats.logs.count"
          :title="t('settings.storage.cleanOldLogs')"
          @click="confirmClean(t('settings.storage.logsLabel'), t('settings.storage.logsNote'), cleanLogs)">
          <PhTrash :size="16" />
        </button>
      </div>
      <div v-if="stats.leftovers.length" class="row">
        <span class="label">
          {{
            t('settings.storage.leftoversDetail', { count: stats.leftovers.length, size: formatBytes(leftoverBytes) })
          }}
        </span>
        <button
          class="icon delete"
          :disabled="!!cleaning || loading"
          :title="t('settings.storage.clean')"
          @click="
            confirmClean(
              t('settings.storage.leftovers'),
              t('settings.storage.leftoversConfirm', { count: stats.leftovers.length }),
              cleanLeftovers,
            )
          ">
          <PhTrash :size="16" />
        </button>
      </div>
    </template>
    <StorageData ref="dataPanel" />
    <n-button quaternary block size="small" :loading="loading" :disabled="!!cleaning" @click="refreshAll">
      <template #icon>
        <n-icon><PhArrowClockwise /></n-icon>
      </template>
      {{ t('common.refresh') }}
    </n-button>
  </div>
</template>

<style scoped>
.storage {
  font-variant-numeric: tabular-nums;
}
.row,
.toggle {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 42px;
}
.row {
  border-top: 1px solid #f3f3f3;
}
button {
  font: inherit;
  color: inherit;
  border: 0;
  padding: 0;
  cursor: pointer;
  background: none;
}
button:disabled {
  opacity: 0.45;
  cursor: default;
}
button:enabled:hover {
  color: #c35d11;
}
.toggle,
.label,
.name {
  flex: 1;
  min-width: 0;
  text-align: left;
}
.toggle[aria-expanded='true'] svg {
  transform: rotate(180deg);
}
.label {
  padding-left: 22px;
}
strong {
  font-weight: 500;
  margin-left: auto;
}
small {
  text-align: right;
  min-width: 78px;
  color: #838387;
  font-size: 12px;
}
.icon {
  display: grid;
  place-items: center;
  width: 28px;
  height: 30px;
  flex: none;
}
.delete:enabled:hover {
  color: #d43535;
}
.entries {
  max-height: 235px;
  overflow: auto;
  background: #f8f8f9;
  border-radius: 9px;
  padding: 0 5px 0 12px;
}
.entries .row {
  min-height: 36px;
}
.name {
  overflow: hidden;
  white-space: nowrap;
  text-overflow: ellipsis;
}
.hint {
  text-align: center;
  color: #888;
  padding: 12px;
}
</style>
