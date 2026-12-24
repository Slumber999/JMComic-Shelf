<script setup lang="ts">
import { open } from '@tauri-apps/plugin-dialog'
import { appDataDir, join } from '@tauri-apps/api/path'
import { NButton, NRadioButton, NRadioGroup, useMessage } from 'naive-ui'
import { PhFolderOpen } from '@phosphor-icons/vue'
import { commands } from '../../../bindings.ts'
import { showError } from '../../../errors.ts'
import { useI18n } from '../../../i18n.ts'
import { useStore } from '../../../store.ts'

const store = useStore()
const { t } = useI18n()
const message = useMessage()
const folders = [
  { key: 'downloadDir', section: 'download', name: '漫画下载' },
  { key: 'exportDir', section: 'export', name: '漫画导出' },
] as const

async function directory(folder: (typeof folders)[number], action: 'choose' | 'open' | 'reset') {
  const config = store.config
  if (!config) return
  try {
    if (action === 'open') {
      const result = await commands.showPathInFileManager(config[folder.key])
      if (result.status === 'error') showError(result.error)
    } else if (action === 'reset') {
      config[folder.key] = await join(await appDataDir(), folder.name)
      message.success(t('settings.' + folder.section + '.dirRestoreSuccess'))
    } else {
      const path = await open({ directory: true, defaultPath: config[folder.key] })
      if (path) config[folder.key] = path
    }
  } catch (error) {
    message.error(String(error))
  }
}
</script>
<template>
  <div v-if="store.config">
    <section v-for="folder in folders" :key="folder.key" class="block">
      <div class="folder-heading">
        <h3>{{ t('settings.' + folder.section + '.dir') }}</h3>
        <n-button
          size="tiny"
          text
          :title="t('settings.' + folder.section + '.dirRestoreTitle')"
          @click="directory(folder, 'reset')">
          {{ t('settings.download.restoreDefault') }}
        </n-button>
      </div>
      <div class="folder">
        <button class="path" :title="store.config[folder.key]" @click="directory(folder, 'choose')">
          {{ store.config[folder.key] }}
        </button>
        <n-button
          size="small"
          quaternary
          :title="t('settings.download.openInFileManager')"
          @click="directory(folder, 'open')">
          <PhFolderOpen :size="18" />
        </n-button>
      </div>
      <div v-if="folder.key === 'downloadDir'" class="field">
        {{ t('settings.download.format') }}
        <n-radio-group v-model:value="store.config.downloadFormat" size="small">
          <n-radio-button value="Jpeg">JPG</n-radio-button>
          <n-radio-button value="Png">PNG</n-radio-button>
          <n-radio-button value="Webp">WebP</n-radio-button>
        </n-radio-group>
      </div>
    </section>
  </div>
</template>
<style scoped>
.folder-heading,
.folder {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.folder {
  padding: 6px 0 10px;
}
.folder-heading h3 {
  margin: 0;
}
.path {
  font: inherit;
  text-align: left;
  border: none;
  border-radius: 7px;
  background: #f6f6f7;
  cursor: pointer;
  flex: 1;
  min-width: 0;
  padding: 9px 10px;
  overflow-wrap: anywhere;
  color: #4d4d50;
}
.path:hover {
  color: #bb5300;
  background: #fff5ec;
}
</style>
