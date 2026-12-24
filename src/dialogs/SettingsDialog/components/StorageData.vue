<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { NButton, useMessage } from 'naive-ui'
import { PhCaretDown, PhArrowsClockwise, PhDownloadSimple, PhUploadSimple } from '@phosphor-icons/vue'
import { commands, type DataStats } from '../../../bindings.ts'
import { formatBytes } from '../../../formatBytes.ts'
import { showError } from '../../../errors.ts'
import { useI18n } from '../../../i18n.ts'
import { useStore } from '../../../store.ts'
import { importFavoriteGroupsBackup, serializeFavoriteGroups } from '../../../mobile/useFavoriteGroups.ts'

const { t } = useI18n()
const message = useMessage()
const store = useStore()
const stats = ref<DataStats>()
const expanded = ref(false)
const loading = ref(false)
const busy = ref(false)
const input = ref<HTMLInputElement>()
const groupSize = computed(() => new TextEncoder().encode(serializeFavoriteGroups()).length)
const exportsByKind = {
  favorites: () => commands.exportFavoritesBackup(),
  groups: () => commands.exportFavoriteGroupsBackup(serializeFavoriteGroups()),
  tags: () => commands.exportTagsBackup(),
  temp: () => commands.exportTempFavoritesBackup(),
}
type Kind = keyof typeof exportsByKind
type ImportKind = Exclude<Kind, 'tags'>
let selected: ImportKind
const rows = computed(
  () =>
    [
      { kind: 'favorites', label: t('settings.storage.favoritesIndex'), bytes: stats.value?.favoritesBytes ?? 0 },
      { kind: 'groups', label: t('settings.storage.favoriteGroups'), bytes: groupSize.value },
      { kind: 'tags', label: t('settings.storage.tagsIndex'), bytes: stats.value?.tagsBytes ?? 0 },
      { kind: 'temp', label: t('settings.storage.tempFavorites'), bytes: stats.value?.tempFavoritesBytes ?? 0 },
    ] as const,
)
const total = computed(() => rows.value.reduce((sum, row) => sum + row.bytes, 0))

async function refresh() {
  if (loading.value) return
  loading.value = true
  try {
    const result = await commands.getDataStats()
    if (result.status === 'error') showError(result.error)
    else stats.value = result.data
  } catch (error) {
    message.error(String(error))
  } finally {
    loading.value = false
  }
}
onMounted(refresh)
defineExpose({ refresh })

async function run(action: () => Promise<void>) {
  if (busy.value || loading.value) return
  busy.value = true
  try {
    await action()
  } catch (error) {
    message.error(String(error))
  } finally {
    busy.value = false
  }
}
function rebuild() {
  void run(async () => {
    const result = await commands.buildFavoritesIndex(0)
    if (result.status === 'error') return showError(result.error)
    message.success(t('settings.storage.indexRebuilt', { total: result.data.total }))
    await refresh()
  })
}
function exportBackup(kind: Kind) {
  void run(async () => {
    const result = await exportsByKind[kind]()
    if (result.status === 'error') return showError(result.error)
    message.success(
      Array.isArray(result.data) ? t('settings.storage.exportedFiles', { count: result.data.length }) : result.data,
    )
  })
}
function choose(kind: ImportKind) {
  selected = kind
  input.value?.click()
}
function importBackup() {
  const file = input.value?.files?.[0]
  if (!file || !input.value) return
  input.value.value = ''
  const kind = selected
  void run(async () => {
    const text = await file.text()
    if (kind === 'groups') {
      try {
        message.success(t('settings.storage.groupsImported', importFavoriteGroupsBackup(text)))
      } catch {
        message.error(t('settings.storage.backupFileInvalid'))
        return
      }
    } else {
      const result =
        kind === 'favorites'
          ? await commands.importFavoritesBackup(text)
          : await commands.importTempFavoritesBackup(text)
      if (result.status === 'error') return showError(result.error)
      store.tempFavoritesRevision++
      message.success(
        t(kind === 'favorites' ? 'settings.storage.importedToTemp' : 'settings.storage.tempFavoritesImported', {
          count: result.data,
        }),
      )
    }
    await refresh()
  })
}
</script>
<template>
  <button class="data-toggle" :aria-expanded="expanded" @click="expanded = !expanded">
    <PhCaretDown :size="14" />
    {{ t('settings.storage.data') }}
    <span>{{ stats ? formatBytes(total) : '—' }}</span>
  </button>
  <div v-if="expanded" class="data-list">
    <input ref="input" type="file" accept=".json,application/json" hidden @change="importBackup" />
    <n-button v-if="!stats" quaternary block size="small" :loading="loading" @click="refresh">
      {{ t('common.retry') }}
    </n-button>
    <template v-else>
      <div v-for="row in rows" :key="row.kind" class="data-row">
        <span>{{ row.label }}</span>
        <small>{{ formatBytes(row.bytes) }}</small>
        <button
          v-if="row.kind === 'favorites'"
          :disabled="busy || loading"
          :title="t('settings.storage.indexRebuild')"
          @click="rebuild">
          <PhArrowsClockwise :size="16" />
        </button>
        <button
          class="export"
          :disabled="busy || loading || !row.bytes"
          :title="t('settings.storage.export') + row.label"
          @click="exportBackup(row.kind)">
          <PhDownloadSimple :size="16" />
        </button>
        <button
          v-if="row.kind !== 'tags'"
          :disabled="busy || loading"
          :title="t('settings.storage.import') + row.label"
          @click="choose(row.kind)">
          <PhUploadSimple :size="16" />
        </button>
      </div>
    </template>
  </div>
</template>
<style scoped>
button {
  font: inherit;
  border: none;
  background: none;
  cursor: pointer;
  padding: 0;
  color: inherit;
  display: flex;
  align-items: center;
}
button:disabled {
  opacity: 0.45;
  cursor: default;
}
button:enabled:hover {
  color: #c35d11;
}
.data-toggle {
  width: 100%;
  gap: 8px;
  min-height: 42px;
  border-top: 1px solid #f3f3f3;
}
.data-toggle[aria-expanded='true'] svg {
  transform: rotate(180deg);
}
.data-toggle span {
  margin-left: auto;
  margin-right: 122px;
  font-weight: 500;
}
.data-list {
  background: #f8f8f9;
  border-radius: 9px;
  padding: 0 6px 0 12px;
  margin-bottom: 6px;
}
.data-row {
  display: grid;
  align-items: center;
  grid-template-columns: minmax(0, 1fr) auto repeat(3, 30px);
  min-height: 38px;
}
.data-row button {
  height: 30px;
  justify-content: center;
  color: #666;
}
.data-row small {
  font-size: 12px;
  color: #838387;
  margin-right: 8px;
}
.export {
  grid-column: 4;
}
</style>
