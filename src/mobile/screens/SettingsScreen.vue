<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import {
  NButton,
  NIcon,
  NPopconfirm,
  NRadio,
  NRadioGroup,
  NSwitch,
  useDialog,
  useMessage,
} from 'naive-ui'
import { PhCaretDown, PhTrash } from '@phosphor-icons/vue'
import { getVersion } from '@tauri-apps/api/app'
import AccountSettings from '../../dialogs/SettingsDialog/components/AccountSettings.vue'
import {
  commands,
  type FavoritesFolderIndex,
  type Language,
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
import { fanMenuEnabled, setFanMenuEnabled } from '../useFanMenu.ts'
import { galleryEnabled, setGalleryEnabled } from '../useGalleryEnabled.ts'

const store = useStore()
const { t } = useI18n()
const message = useMessage()
const dialog = useDialog()

/// 切到本地历史前说明：本地历史不会跨端同步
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

/// 手机端设置一页四段：账号 → 界面 → 空间 → 关于，不再做横向分组
const REPO_URL = 'https://github.com/Slumber999/JMComic-Shelf'
const version = ref('')

/// 空间段与桌面 StorageSettings 同款，只去掉「刷新」和「打开文件夹」两个按钮
const stats = ref<StorageStats>()
const loading = ref(true)
/// 正在清理哪一项（用来显示 loading，同时避免重复点击）
const cleaning = ref<string>()

/// 收藏索引：只看/重建 folderId=0 这层（「全部收藏」），其余层在收藏夹页按需建立
const favoritesIndex = ref<FavoritesFolderIndex | null>(null)
const rebuildingIndex = ref(false)

const indexStatusText = computed(() => {
  if (favoritesIndex.value === null) {
    return t('settings.storage.indexMissing')
  }
  return t('settings.storage.indexStatus', {
    time: new Date(favoritesIndex.value.updatedAt).toLocaleString(),
    count: favoritesIndex.value.total,
  })
})


async function refreshFavoritesIndex() {
  try {
    favoritesIndex.value = await commands.getFavoritesIndex(0)
  } catch (error) {
    console.error(error)
  }
}

/// 全量重建：整层覆盖，建完刷新状态并把总数报给用户
async function rebuildFavoritesIndex() {
  rebuildingIndex.value = true
  try {
    const result = await commands.buildFavoritesIndex(0)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    await refreshFavoritesIndex()
    message.success(t('settings.storage.indexRebuilt', { total: result.data.total }))
  } catch (error) {
    console.error(error)
  } finally {
    rebuildingIndex.value = false
  }
}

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
  void refreshFavoritesIndex()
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
      <div class="field">
        <span class="field-label">{{ t('settings.language') }}</span>
        <n-radio-group :value="store.config?.language" size="small" @update:value="onLanguageChange">
          <n-radio v-for="option in localeOptions" :key="option.value" :value="option.value">
            {{ option.label }}
          </n-radio>
        </n-radio-group>
      </div>
      <div class="field">
        <div class="field-row">
          <span class="field-label">{{ t('mobile.readerVolumeLabel') }}</span>
          <n-switch :value="readerVolumeKeys" size="small" @update:value="setReaderVolumeKeys" />
        </div>
      </div>
      <div class="field">
        <div class="field-row">
          <span class="field-label">{{ t('mobile.longPressSaveLabel') }}</span>
          <n-switch :value="longPressSave" size="small" @update:value="setLongPressSave" />
        </div>
      </div>
      <div class="field">
        <div class="field-row">
          <span class="field-label">{{ t('interface.hideRareTags') }}</span>
          <n-switch :value="hideRareTags" size="small" @update:value="setHideRareTags" />
        </div>
      </div>
      <div class="field">
        <div class="field-row">
          <span class="field-label">{{ t('interface.showFanMenu') }}</span>
          <n-switch :value="fanMenuEnabled" size="small" @update:value="setFanMenuEnabled" />
        </div>
      </div>
      <div class="field">
        <div class="field-row">
          <span class="field-label">{{ t('mobile.showGallery') }}</span>
          <n-switch :value="galleryEnabled" size="small" @update:value="setGalleryEnabled" />
        </div>
      </div>
      <div class="field">
        <span class="field-label">{{ t('settings.historySource') }}</span>
        <n-radio-group :value="historySource" size="small" @update:value="onHistorySourceChange">
          <n-radio value="official">{{ t('settings.historyOfficial') }}</n-radio>
          <n-radio value="local">{{ t('settings.historyLocal') }}</n-radio>
        </n-radio-group>
      </div>
    </section>

    <section class="block">
      <h2 class="block-title">{{ t('settings.tab.storage') }}</h2>

      <!-- 占用统计：三个目录的字节数、数量与路径，刷新按钮已去掉 -->
      <div class="sub-head">
        <span class="field-label">{{ t('settings.storage.usage') }}</span>
        <span v-if="loading" class="field-hint">{{ t('settings.storage.counting') }}</span>
      </div>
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
            <span class="dir-name">{{ t('mobile.gallery') }}</span>
            <span class="usage-size">{{ formatBytes(stats.gallery.bytes) }}</span>
            <span class="usage-count">{{ t('settings.storage.pageCount', { count: stats.gallery.count }) }}</span>
            <span class="dir-spacer" />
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
      </div>
      <p v-else-if="!loading" class="field-hint">{{ t('settings.storage.countingShort') }}</p>



      <!-- 收藏索引：搜索收藏夹要用的本地文件，重建就是整层覆盖 -->
      <div class="card">
        <span class="card-title">{{ t('settings.storage.indexTitle') }}</span>
        <div class="entry-row">
          <span class="entry-text">{{ indexStatusText }}</span>
          <n-button
            class="shrink-0"
            size="small"
            type="primary"
            quaternary
            :loading="rebuildingIndex"
            @click="rebuildFavoritesIndex">
            {{ t('settings.storage.indexRebuild') }}
          </n-button>
        </div>
      </div>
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
  </section>
</template>

<style scoped>
.settings {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-height: 100%;
  padding: 12px 12px 24px;
  background: #f5f5f6;
}

/* 段与段之间靠留白 + 各自的白底卡片区分，不再用 tabs */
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
  flex-direction: column;
  gap: 8px;
}

.field + .field {
  margin-top: 16px;
  padding-top: 16px;
  border-top: 1px solid #eee;
}

.field-row {
  display: flex;
  align-items: center;
  gap: 12px;
}

.field-label {
  color: #333;
  font-size: 13px;
  font-weight: 600;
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

/* 窄屏下单选组排不进一行：允许换行，避免整页横向滚动 */
.block :deep(.n-radio-group) {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  height: auto;
  line-height: normal;
  white-space: normal;
}
</style>
