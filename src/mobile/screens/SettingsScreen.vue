<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  NButton,
  NDropdown,
  NIcon,
  NPopconfirm,
  NSelect,
  NSwitch,
  useDialog,
  useMessage,
} from 'naive-ui'
import {
  PhArrowsClockwise,
  PhCaretDown,
  PhCaretRight,
  PhSlidersHorizontal,
  PhDownloadSimple,
  PhTrash,
  PhUploadSimple,
} from '@phosphor-icons/vue'
import { getVersion } from '@tauri-apps/api/app'
import AccountSettings from '../../dialogs/SettingsDialog/components/AccountSettings.vue'
import {
  commands,
  type Language,
  type DataStats,
  type LocalLibrarySource,
  type StorageEntry,
  type StorageStats,
} from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { formatBytes } from '../../formatBytes.ts'
import { localeOptions, setLocale, useI18n, type Locale } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { readerVolumeKeys, setReaderVolumeKeys } from '../useReaderVolume.ts'
import { longPressSave, setLongPressSave } from '../useLongPressSave.ts'
import { hideRareTags, setHideRareTags } from '../../hideRareTags.ts'
import { historySource, setHistorySource, type HistorySource } from '../../historySource.ts'
import { LOCAL_HISTORY_LIMITS, localHistoryLimit, setLocalHistoryLimit } from '../../reader/history.ts'
import { fanMenuEnabled, setFanMenuEnabled } from '../useFanMenu.ts'
import { galleryEnabled, setGalleryEnabled } from '../useGalleryEnabled.ts'
import { importFavoriteGroupsBackup, serializeFavoriteGroups } from '../useFavoriteGroups.ts'
import LayoutEditor from '../components/LayoutEditor.vue'

const editingLayout = ref(false)

const store = useStore()
const { t } = useI18n()
const message = useMessage()
const dialog = useDialog()
const historySourceOptions = computed(() => [
  { label: t('settings.historyOfficial'), value: 'official' },
  { label: t('settings.historyLocal'), value: 'local' },
])

function onHistorySourceSelect(value: string | number) {
  onHistorySourceChange(value as HistorySource)
}

const historyLimitOptions = computed(() =>
  LOCAL_HISTORY_LIMITS.map((limit) => ({
    label: t('mobile.historyLimitOption', { count: limit }),
    value: limit,
  })),
)

function onLocalHistoryLimitChange(value: number) {
  setLocalHistoryLimit(value)
}

function onHistorySourceChange(value: HistorySource) {
  if (value !== 'local' || historySource.value === 'local') {
    setHistorySource(value)
    return
  }
  dialog.warning({
    title: t('settings.historyLocalWarningTitle'),
    content: () => t('settings.historyLocalWarningContent'),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => setHistorySource('local'),
  })
}

const REPO_URL = 'https://github.com/Slumber999/JMComic-Shelf'
const version = ref('')

/// 空间段与桌面 StorageSettings 同款，只去掉「刷新」和「打开文件夹」两个按钮
const stats = ref<StorageStats>()
const dataStats = ref<DataStats>()
const favoriteGroupsBytes = computed(
  () => new TextEncoder().encode(serializeFavoriteGroups()).length,
)
const dataExpanded = ref(false)
const dataLoading = ref(false)
const galleryImporting = ref(false)
const loading = ref(true)
const cleaning = ref<string>()

const rebuildingIndex = ref(false)

type CleanResult = Awaited<ReturnType<typeof commands.cleanStorageLogs>>

async function refresh() {
  loading.value = true
  try {
    const result = await commands.getStorageStats()
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    stats.value = result.data
  } catch (error) {
    console.error(error)
  } finally {
    loading.value = false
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
  cleaning.value = key
  try {
    handleCleanResult(await clean(), what)
  } finally {
    cleaning.value = undefined
  }
}


function cleanLogs() {
  void runClean('logs', () => commands.cleanStorageLogs(), t('settings.storage.oldLogs'))
}

function confirmCleanLogs() {
  dialog.warning({
    title: t('settings.storage.logsLabel'),
    content: () => t('settings.storage.logsNote'),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: cleanLogs,
  })
}

/// 展开某个目录：按需拉全部条目，固定高度滚动
const expandedSource = ref<LocalLibrarySource>()
const dirEntries = ref<StorageEntry[]>([])
const dirLoading = ref(false)

async function loadDirEntries(source: LocalLibrarySource) {
  dirLoading.value = true
  try {
    const result = await commands.getStorageEntries(source)
    if (result.status === 'error') {
      showError(result.error)
      dirEntries.value = []
      return
    }
    dirEntries.value = result.data
  } catch (error) {
    console.error(error)
  } finally {
    dirLoading.value = false
  }
}

async function loadDataStats() {
  dataLoading.value = true
  try {
    const result = await commands.getDataStats()
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    dataStats.value = result.data
  } catch (error) {
    console.error(error)
  } finally {
    dataLoading.value = false
  }
}

function toggleData() {
  dataExpanded.value = !dataExpanded.value
  if (dataExpanded.value && dataStats.value === undefined) {
    void loadDataStats()
  }
}

async function exportData(kind: 'favorites' | 'tags' | 'gallery' | 'temp' | 'groups') {
  let result
  if (kind === 'favorites') {
    result = await commands.exportFavoritesBackup()
  } else if (kind === 'tags') {
    result = await commands.exportTagsBackup()
  } else if (kind === 'temp') {
    result = await commands.exportTempFavoritesBackup()
  } else if (kind === 'groups') {
    result = await commands.exportFavoriteGroupsBackup(serializeFavoriteGroups())
  } else {
    result = await commands.exportGalleryBackup()
  }
  if (result.status === 'error') {
    showError(result.error)
    return
  }
  const text =
    kind === 'favorites'
      ? t('settings.storage.exportedFiles', { count: result.data.length })
      : String(result.data)
  message.success(text)
}

async function rebuildFavoriteIndex() {
  rebuildingIndex.value = true
  try {
    const result = await commands.buildFavoritesIndex(0)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    await loadDataStats()
  } finally {
    rebuildingIndex.value = false
  }
}

async function finishGalleryImport(imported: number, skipped: number) {
  await loadDataStats()
  message.success(t('settings.storage.galleryImported', { imported, skipped }))
}

type GalleryBridgeWindow = Window & {
  __jmGalleryFolderPicked?: (path: string) => void
  JMGallery?: { pickGalleryFolder?: () => void }
}

type ImportKind = 'favorites' | 'temp' | 'groups' | 'galleryZip'

const backupInput = ref<HTMLInputElement>()
const folderInput = ref<HTMLInputElement>()
const pendingFileKind = ref<ImportKind>('favorites')

function importErrorMessage(kind: ImportKind): string {
  return kind === 'galleryZip'
    ? t('settings.storage.galleryZipInvalid')
    : t('settings.storage.backupFileInvalid')
}

function base64OfBytes(bytes: Uint8Array): string {
  let binary = ''
  const chunk = 0x8000
  for (let offset = 0; offset < bytes.length; offset += chunk) {
    binary += String.fromCharCode(...bytes.subarray(offset, offset + chunk))
  }
  return btoa(binary)
}

function pickBackupFile(kind: ImportKind) {
  pendingFileKind.value = kind
  const input = backupInput.value
  if (input === undefined) return
  input.accept = kind === 'galleryZip' ? '.zip,application/zip' : '.json,application/json'
  input.click()
}

async function onBackupFile(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (file === undefined) return
  const kind = pendingFileKind.value
  galleryImporting.value = true
  try {
    if (kind === 'galleryZip') {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const result = await commands.galleryImportZip(base64OfBytes(bytes))
      if (result.status === 'error') {
        message.error(importErrorMessage(kind))
        return
      }
      await finishGalleryImport(result.data.imported, result.data.skipped)
      return
    }
    const text = await file.text()
    if (kind === 'favorites') {
      const result = await commands.importFavoritesBackup(text)
      if (result.status === 'error') {
        message.error(importErrorMessage(kind))
        return
      }
      message.success(t('settings.storage.importedToTemp', { count: result.data }))
    } else if (kind === 'temp') {
      const result = await commands.importTempFavoritesBackup(text)
      if (result.status === 'error') {
        message.error(importErrorMessage(kind))
        return
      }
      message.success(t('settings.storage.tempFavoritesImported', { count: result.data }))
    } else {
      const result = importFavoriteGroupsBackup(text)
      message.success(t('settings.storage.groupsImported', result))
    }
    await loadDataStats()
  } catch (error) {
    console.error(error)
    message.error(importErrorMessage(kind))
  } finally {
    galleryImporting.value = false
  }
}

function readFolderFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result ?? '')
      resolve(result.slice(result.indexOf(',') + 1))
    }
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(file)
  })
}

async function onFolderFiles(event: Event) {
  const input = event.target as HTMLInputElement
  const selected = Array.from(input.files ?? [])
  input.value = ''
  if (selected.length === 0) return
  const withPath = selected.map((file) => ({
    file,
    path: (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name,
  }))
  if (!withPath.some((entry) => entry.path.endsWith('index.json'))) {
    message.error(t('settings.storage.galleryFolderInvalid'))
    return
  }
  galleryImporting.value = true
  try {
    const files = await Promise.all(
      withPath
        .filter(
          (entry) =>
            entry.path.endsWith('index.json') ||
            entry.path.startsWith('images/') ||
            entry.path.includes('/images/'),
        )
        .map(async (entry) => ({ path: entry.path, data: await readFolderFile(entry.file) })),
    )
    const result = await commands.galleryImportFolder(files)
    if (result.status === 'error') {
      message.error(t('settings.storage.galleryFolderInvalid'))
      return
    }
    await finishGalleryImport(result.data.imported, result.data.skipped)
  } catch (error) {
    console.error(error)
    message.error(t('settings.storage.galleryFolderInvalid'))
  } finally {
    galleryImporting.value = false
  }
}

const galleryImportOptions = computed(() => [
  { label: t('settings.storage.galleryImportZip'), key: 'zip' },
  { label: t('settings.storage.galleryImportFolder'), key: 'folder' },
])

function handleGalleryImport(key: string) {
  if (key === 'zip') {
    pickBackupFile('galleryZip')
  } else if (key === 'folder') {
    pickGalleryFolder()
  }
}

function pickGalleryFolder() {
  const bridge = (window as GalleryBridgeWindow).JMGallery
  if (bridge?.pickGalleryFolder === undefined) {
    folderInput.value?.click()
    return
  }
  const target = window as GalleryBridgeWindow
  target.__jmGalleryFolderPicked = (path: string) => {
    delete target.__jmGalleryFolderPicked
    if (path === 'CANCEL') return
    if (path.startsWith('ERR:')) {
      message.error(t('settings.storage.galleryFolderInvalid'))
      return
    }
    void importGalleryFolderPath(path)
  }
  bridge.pickGalleryFolder()
}

async function importGalleryFolderPath(path: string) {
  galleryImporting.value = true
  try {
    const result = await commands.galleryImportPath(path)
    if (result.status === 'error') {
      message.error(t('settings.storage.galleryFolderInvalid'))
      return
    }
    await finishGalleryImport(result.data.imported, result.data.skipped)
  } catch (error) {
    console.error(error)
    message.error(t('settings.storage.galleryFolderInvalid'))
  } finally {
    galleryImporting.value = false
  }
}
function toggleDir(source: LocalLibrarySource) {
  if (expandedSource.value === source) {
    expandedSource.value = undefined
    return
  }
  expandedSource.value = source
  void loadDirEntries(source)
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
  if (expandedSource.value === source) {
    await loadDirEntries(source)
  }
}


onMounted(async () => {
  try {
    version.value = await getVersion()
  } catch {
    // 浏览器预览没有 Tauri 后端，保留空版本号
    version.value = ''
  }

  void refresh()
  void loadDataStats()
})

function onLanguageChange(value: string | number) {
  if (store.config === undefined) {
    return
  }
  store.config.language = value as Language
  setLocale(value as Locale)
}

/// 仓库地址整行可点，点了复制链接
async function copyRepoUrl() {
  if (navigator.clipboard?.writeText === undefined) {
    message.warning(t('common.copyFailed'))
    return
  }
  try {
    await navigator.clipboard.writeText(REPO_URL)
    message.success(t('common.copied'))
  } catch (error) {
    console.error(error)
    message.warning(t('common.copyFailed'))
  }
}
</script>

<template>
  <section class="settings">
    <section class="block">
      <h2 class="block-title">{{ t('settings.tab.account') }}</h2>
      <account-settings />
    </section>

    <section class="block">
      <h2 class="block-title">{{ t('settings.tab.interface') }}</h2>
      <button type="button" class="field layout-link" @click="editingLayout = true">
        <PhSlidersHorizontal :size="19" color="#ed7300" />
        <span class="field-label">{{ t('layout.title') }}</span>
        <PhCaretRight :size="16" color="#98989e" />
      </button>
      <div class="field">
        <span class="field-label">{{ t('settings.language') }}</span>
        <n-select
          class="field-select"
          size="small"
          :value="store.config?.language"
          :options="localeOptions"
          @update:value="onLanguageChange" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('interface.showFanMenu') }}</span>
        <n-switch :value="fanMenuEnabled" size="small" @update:value="setFanMenuEnabled" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('mobile.showGallery') }}</span>
        <n-switch :value="galleryEnabled" size="small" @update:value="setGalleryEnabled" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('mobile.readerVolumeLabel') }}</span>
        <n-switch :value="readerVolumeKeys" size="small" @update:value="setReaderVolumeKeys" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('mobile.longPressSaveLabel') }}</span>
        <n-switch :value="longPressSave" size="small" @update:value="setLongPressSave" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('interface.hideRareTags') }}</span>
        <n-switch :value="hideRareTags" size="small" @update:value="setHideRareTags" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('settings.historySource') }}</span>
        <n-select
          class="field-select"
          size="small"
          :value="historySource"
          :options="historySourceOptions"
          @update:value="onHistorySourceSelect" />
      </div>
      <div class="field">
        <span class="field-label">{{ t('mobile.historyLimitLabel') }}</span>
        <n-select
          class="field-select"
          size="small"
          :value="localHistoryLimit"
          :options="historyLimitOptions"
          @update:value="onLocalHistoryLimitChange" />
      </div>
    </section>

    <section class="block">
      <h2 class="block-title">{{ t('settings.tab.storage') }}</h2>

      <!-- 占用统计：三个目录的字节数、数量与路径，刷新按钮已去掉 -->
      <div v-if="stats !== undefined" class="dir-list">
        <div v-for="source in (['DownloadDir', 'ExportDir'] as const)" :key="source" class="dir-group">
          <div class="dir-row">
            <button class="dir-line dir-toggle" type="button" @click="toggleDir(source)">
              <span class="dir-name">{{ source === 'DownloadDir' ? t('settings.download.dir') : t('settings.export.dir') }}</span>
              <span class="usage-size">{{ formatBytes(source === 'DownloadDir' ? stats.download.bytes : stats.export.bytes) }}</span>
              <span class="usage-count">
                {{
                  t('settings.storage.comicCount', {
                    count: source === 'DownloadDir' ? stats.download.count : stats.export.count,
                  })
                }}
              </span>
              <ph-caret-down
                :size="14"
                class="chevron"
                :class="{ open: expandedSource === source }" />
            </button>
          </div>
          <div v-if="expandedSource === source" class="dir-entries">
            <span v-if="dirLoading" class="field-hint">{{ t('common.loading') }}</span>
            <template v-else>
              <div v-for="item in dirEntries" :key="item.path" class="comic-row">
                <span class="comic-name" :title="item.name">{{ item.name }}</span>
                <span class="comic-size">{{ formatBytes(item.bytes) }}</span>
                <n-popconfirm @positive-click="deleteComic(item)">
                  <template #trigger>
                    <n-button
                      size="tiny"
                      quaternary
                      type="error"
                      :loading="cleaning === `comic-${item.comicId}-${item.source}`">
                      <template #icon>
                        <n-icon><PhTrash /></n-icon>
                      </template>
                    </n-button>
                  </template>
                  {{
                    t('settings.storage.deleteConfirm', {
                      name: item.name,
                      kind: item.source === 'ExportDir' ? t('settings.storage.exportFile') : t('settings.storage.downloadFile'),
                      size: formatBytes(item.bytes),
                    })
                  }}<br />
                  {{ t('settings.storage.filesDeleted') }}
                </n-popconfirm>
              </div>
              <span v-if="dirEntries.length === 0" class="field-hint">{{ t('settings.storage.none') }}</span>
            </template>
          </div>
        </div>

        <div class="dir-row">
          <div class="dir-line">
            <span class="dir-name">{{ t('settings.storage.logsLabel') }}</span>
            <span class="usage-size">{{ formatBytes(stats.logs.bytes) }}</span>
            <span class="usage-count">{{ t('settings.storage.fileCount', { count: stats.logs.count }) }}</span>
            <button class="dir-trash" type="button" @click="confirmCleanLogs">
              <ph-trash :size="15" />
            </button>
          </div>
        </div>
        <div class="dir-row">
          <button class="dir-line dir-toggle" type="button" @click="toggleData">
            <span class="dir-name">{{ t('settings.storage.data') }}</span>
            <span class="usage-size">{{ dataStats === undefined ? '—' : formatBytes(dataStats.favoritesBytes + dataStats.tagsBytes + dataStats.galleryBytes + dataStats.tempFavoritesBytes + favoriteGroupsBytes) }}</span>
            <span class="usage-count" />
            <ph-caret-down :size="14" class="chevron" :class="{ open: dataExpanded }" />
          </button>
        </div>
        <div v-if="dataExpanded" class="dir-entries data-entries">
          <span v-if="dataLoading || dataStats === undefined" class="field-hint">{{ t('common.loading') }}</span>
          <template v-else>
            <div class="data-row">
              <span class="comic-name">{{ t('settings.storage.favoritesIndex') }}</span>
              <span class="comic-size">{{ formatBytes(dataStats.favoritesBytes) }}</span>
              <button class="data-icon" type="button" :title="t('settings.storage.indexRebuild')" :disabled="rebuildingIndex" @click="rebuildFavoriteIndex">
                <ph-arrows-clockwise :size="15" />
              </button>
              <button class="data-icon" type="button" :title="t('settings.storage.export')" @click="exportData('favorites')">
                <ph-download-simple :size="15" />
              </button>
              <button class="data-icon" type="button" :title="t('settings.storage.import')" @click="pickBackupFile('favorites')">
                <ph-upload-simple :size="15" />
              </button>
            </div>
            <div class="data-row">
              <span class="comic-name">{{ t('settings.storage.favoriteGroups') }}</span>
              <span class="comic-size">{{ formatBytes(favoriteGroupsBytes) }}</span>
              <span class="data-slot" />
              <button class="data-icon" type="button" :title="t('settings.storage.export')" @click="exportData('groups')">
                <ph-download-simple :size="15" />
              </button>
              <button class="data-icon" type="button" :title="t('settings.storage.import')" :disabled="galleryImporting" @click="pickBackupFile('groups')">
                <ph-upload-simple :size="15" />
              </button>
            </div>
            <div class="data-row">
              <span class="comic-name">{{ t('settings.storage.tagsIndex') }}</span>
              <span class="comic-size">{{ formatBytes(dataStats.tagsBytes) }}</span>
              <span class="data-slot" />
              <button class="data-icon" type="button" :title="t('settings.storage.export')" @click="exportData('tags')">
                <ph-download-simple :size="15" />
              </button>
              <span class="data-slot" />
            </div>
            <div class="data-row">
              <span class="comic-name">{{ t('mobile.gallery') }}</span>
              <span class="comic-size">{{ formatBytes(dataStats.galleryBytes) }}</span>
              <span class="data-slot" />
              <button class="data-icon" type="button" :title="t('settings.storage.export')" @click="exportData('gallery')">
                <ph-download-simple :size="15" />
              </button>
              <n-dropdown trigger="click" :options="galleryImportOptions" @select="handleGalleryImport">
                <button class="data-icon" type="button" :title="t('settings.storage.import')" :disabled="galleryImporting">
                  <ph-upload-simple :size="15" />
                </button>
              </n-dropdown>
            </div>
            <div class="data-row">
              <span class="comic-name">{{ t('settings.storage.tempFavorites') }}</span>
              <span class="comic-size">{{ formatBytes(dataStats.tempFavoritesBytes) }}</span>
              <span class="data-slot" />
              <button class="data-icon" type="button" :title="t('settings.storage.export')" @click="exportData('temp')">
                <ph-download-simple :size="15" />
              </button>
              <button class="data-icon" type="button" :title="t('settings.storage.import')" :disabled="galleryImporting" @click="pickBackupFile('temp')">
                <ph-upload-simple :size="15" />
              </button>
            </div>
          </template>
        </div>
      </div>
      <p v-else-if="!loading" class="field-hint">{{ t('settings.storage.countingShort') }}</p>




    </section>

    <section class="block">
      <h2 class="block-title">{{ t('app.about') }}</h2>
      <div class="about-row">
        <span class="about-label">{{ t('about.version') }}</span>
        <span class="about-value">{{ version === '' ? '—' : `v${version}` }}</span>
      </div>
      <button class="repo-row" type="button" :title="t('common.clickToCopy')" @click="copyRepoUrl">
        <span class="about-label">{{ t('mobile.repoAddress') }}</span>
        <span class="repo-value">{{ REPO_URL }}</span>
      </button>
    </section>
    <input ref="backupInput" type="file" hidden @change="onBackupFile" />
    <LayoutEditor v-if="editingLayout" @close="editingLayout = false" />
    <input ref="folderInput" type="file" webkitdirectory multiple hidden @change="onFolderFiles" />
  </section>
</template>

<style scoped>
.layout-link {
  width: 100%;
  padding: 0;
  border: none;
  background: transparent;
  text-align: left;
}
.settings {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 100%;
  padding: 12px 12px 24px;
  background: #f5f5f6;
}

.block {
  padding: 14px;
  border-radius: 14px;
  background: #fff;
}

.block-title {
  margin: 0 0 12px;
  color: #888;
  font-size: 13px;
  font-weight: 600;
}

.field {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  min-height: 44px;
}

.field + .field {
  border-top: 1px solid #f2f2f2;
}

.field-label {
  flex: 1;
  min-width: 0;
  color: #333;
  font-size: 13px;
  font-weight: 500;
}

.field-select {
  width: 128px;
  flex: 0 0 auto;
}

.field :deep(.n-radio-group) {
  flex: 0 0 auto;
}

.field-hint {
  margin: 0;
  color: #999;
  font-size: 11px;
  line-height: 1.5;
}

.sub-head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.dir-list {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin-top: 10px;
}

.dir-row {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.dir-line {
  display: flex;
  align-items: center;
  gap: 8px;
}

.dir-toggle {
  width: 100%;
  padding: 0;
  border: none;
  background: none;
  text-align: left;
}

.chevron {
  flex: 0 0 auto;
  color: #999;
  transition: transform 0.2s ease;
}

.chevron.open {
  transform: rotate(180deg);
}

.dir-spacer {
  flex: 0 0 16px;
}

.data-entries {
  max-height: 40vh;
}

.data-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 26px;
  font-size: 13px;
}

.data-slot {
  flex: 0 0 18px;
}

.data-icon {
  display: flex;
  flex: 0 0 18px;
  align-items: center;
  justify-content: center;
  height: 18px;
  padding: 0;
  border: none;
  background: none;
  color: #666;
}

.data-icon:disabled {
  opacity: 0.4;
}

.dir-trash {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  padding: 0;
  border: none;
  background: none;
  color: #999;
}

.dir-group {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.dir-entries {
  display: flex;
  flex-direction: column;
  gap: 9px;
  max-height: 66vh;
  padding: 9px 10px;
  overflow-y: auto;
  border: 1px solid #eee;
  border-radius: 10px;
}

.dir-name {
  flex: 1;
  color: #333;
  font-size: 13px;
}

.usage-size {
  color: #111;
  font-size: 13px;
  font-weight: 600;
}

.usage-count {
  min-width: 54px;
  text-align: right;
  color: #999;
  font-size: 12px;
}

/* 可清理 / 最大占用 / 索引三块：和桌面一样用细边框分区 */
.card {
  display: flex;
  flex-direction: column;
  gap: 10px;
  margin-top: 14px;
  padding: 10px;
  border: 1px solid #eee;
  border-radius: 10px;
}

.card-title {
  color: #333;
  font-size: 13px;
  font-weight: 600;
}

.entry-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.entry-text {
  flex: 1;
  min-width: 0;
  color: #333;
  line-height: 1.5;
}

.comic-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
}

.comic-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  color: #333;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.comic-tag {
  color: #999;
  font-size: 11px;
}

.comic-size {
  flex-shrink: 0;
  color: #333;
}

.about-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.about-label {
  color: #333;
  font-size: 13px;
  font-weight: 600;
}

.about-value {
  color: #555;
  font-size: 13px;
}

.repo-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  width: 100%;
  margin-top: 14px;
  padding: 14px 0 0;
  border: none;
  border-top: 1px solid #eee;
  background: none;
  text-align: left;
}

.repo-value {
  overflow-wrap: anywhere;
  color: #d96200;
  font-family: ui-monospace, SFMono-Regular, Consolas, monospace;
  font-size: 12px;
  line-height: 1.5;
}

.block :deep(.n-radio-group) {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  height: auto;
  line-height: normal;
  white-space: normal;
}
</style>
