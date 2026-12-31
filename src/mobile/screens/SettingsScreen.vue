<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { NSelect, NSwitch, useDialog, useMessage } from 'naive-ui'
import { PhCaretRight, PhSlidersHorizontal } from '@phosphor-icons/vue'
import StorageSettings from '../components/StorageSettings.vue'
import { getVersion } from '@tauri-apps/api/app'
import AccountSettings from '../../dialogs/SettingsDialog/components/AccountSettings.vue'
import type { Language } from '../../bindings.ts'
import { localeOptions, setLocale, useI18n, type Locale } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { readerVolumeKeys, setReaderVolumeKeys } from '../useReaderVolume.ts'
import { longPressSave, setLongPressSave } from '../useLongPressSave.ts'
import { hideRareTags, setHideRareTags } from '../../hideRareTags.ts'
import { historySource, setHistorySource, type HistorySource } from '../../historySource.ts'
import { LOCAL_HISTORY_LIMITS, localHistoryLimit, setLocalHistoryLimit } from '../../reader/history.ts'
import { fanMenuEnabled, setFanMenuEnabled } from '../useFanMenu.ts'
import { galleryEnabled, setGalleryEnabled } from '../useGalleryEnabled.ts'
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

onMounted(async () => {
  try {
    version.value = await getVersion()
  } catch {
    // 浏览器预览没有 Tauri 后端，保留空版本号
    version.value = ''
  }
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
      <StorageSettings />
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
    <LayoutEditor v-if="editingLayout" @close="editingLayout = false" />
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
