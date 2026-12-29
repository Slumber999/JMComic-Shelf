<script setup lang="ts">
import { ref } from 'vue'
import { PhCaretRight, PhGlobe, PhHardDrives, PhFolderOpen } from '@phosphor-icons/vue'
import AccountSettings from './components/AccountSettings.vue'
import InterfaceSettings from './components/InterfaceSettings.vue'
import TransferSettings from './components/TransferSettings.vue'
import NetworkSettings from './components/NetworkSettings.vue'
import StorageSettings from './components/StorageSettings.vue'
import { commands } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import { showError } from '../../errors.ts'
const { t } = useI18n()
const sections = [
  { key: 'account', view: AccountSettings },
  { key: 'interface', view: InterfaceSettings },
  { key: 'transfer', view: TransferSettings },
  { key: 'network', icon: PhGlobe, view: NetworkSettings },
  { key: 'storage', icon: PhHardDrives, view: StorageSettings },
] as const
const expanded = ref('')
async function showConfigInFileManager() {
  const result = await commands.showConfigDirInFileManager()
  if (result.status === 'error') showError(result.error)
}
</script>
<template>
  <div class="options">
    <template v-for="section in sections" :key="section.key">
      <section v-if="section.key === 'account' || section.key === 'interface'" class="block">
        <h3>{{ t('settings.tab.' + section.key) }}</h3>
        <component :is="section.view" />
      </section>
      <component v-else-if="section.key === 'transfer'" :is="section.view" />
      <section v-else class="block extra">
        <button
          class="section-toggle"
          :aria-expanded="expanded === section.key"
          @click="expanded = expanded === section.key ? '' : section.key">
          <component :is="section.icon" :size="18" />
          {{ t('settings.tab.' + section.key) }}
          <PhCaretRight class="arrow" :size="14" />
        </button>
        <div v-if="expanded === section.key" class="subsection"><component :is="section.view" /></div>
      </section>
    </template>
    <button class="config" @click="showConfigInFileManager">
      <PhFolderOpen :size="16" />
      {{ t('settingsDialog.openConfigDir') }}
    </button>
  </div>
</template>
<style scoped>
.options {
  overflow: auto;
  flex: 1;
  padding: 12px 14px 18px;
  background: #f5f5f6;
  font-size: 13px;
}
.options :deep(.block) {
  padding: 14px 16px 6px;
  border-radius: 14px;
  background: white;
  margin-bottom: 12px;
}
.options :deep(h3) {
  font-size: 13px;
  color: #78787c;
  font-weight: 600;
  margin: 0 0 5px;
}
.options :deep(.field) {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-height: 44px;
  color: #333;
}
.options :deep(.field:not(:first-child)) {
  border-top: 1px solid #f2f2f2;
}
.options .block.extra {
  padding: 0;
}
.section-toggle,
.config {
  border: 0;
  cursor: pointer;
  color: inherit;
  background: none;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 14px 16px;
  width: 100%;
  font: inherit;
}
.section-toggle:hover,
.section-toggle[aria-expanded='true'],
.config:hover {
  color: #c35d11;
}
.arrow {
  margin-left: auto;
  color: #999;
}
[aria-expanded='true'] .arrow {
  transform: rotate(90deg);
}
.config {
  color: #79797e;
  justify-content: center;
  padding: 6px;
}
.subsection {
  padding: 0 16px 16px;
  overflow-wrap: anywhere;
}
</style>
