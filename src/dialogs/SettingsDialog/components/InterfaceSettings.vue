<script setup lang="ts">
import { useStore } from '../../../store.ts'
import { NRadioButton, NRadioGroup, NSwitch, useDialog } from 'naive-ui'
import { localeOptions, setLocale, useI18n, type Locale } from '../../../i18n.ts'
import { hideRareTags, setHideRareTags } from '../../../hideRareTags.ts'
import { historySource, setHistorySource, type HistorySource } from '../../../historySource.ts'
import { LOCAL_HISTORY_LIMITS, localHistoryLimit, setLocalHistoryLimit } from '../../../reader/history.ts'
import { Language } from '../../../bindings.ts'

const store = useStore()
const { t } = useI18n()
const dialog = useDialog()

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

function onLanguageChange(value: string | number) {
  if (store.config === undefined) {
    return
  }
  store.config.language = value as Language
  setLocale(value as Locale)
}
</script>
<template>
  <div>
    <div class="field">
      <span>{{ t('settings.language') }}</span>
      <n-radio-group size="small" :value="store.config?.language" @update:value="onLanguageChange">
        <n-radio-button v-for="option in localeOptions" :key="option.value" :value="option.value">
          {{ option.label }}
        </n-radio-button>
      </n-radio-group>
    </div>
    <div class="field">
      <span>{{ t('settings.historySource') }}</span>
      <n-radio-group size="small" :value="historySource" @update:value="onHistorySourceChange">
        <n-radio-button value="official">{{ t('settings.historyOfficial') }}</n-radio-button>
        <n-radio-button value="local">{{ t('settings.historyLocal') }}</n-radio-button>
      </n-radio-group>
    </div>
    <div class="field">
      <span>{{ t('mobile.historyLimitLabel') }}</span>
      <n-radio-group
        size="small"
        :value="localHistoryLimit"
        @update:value="(value) => setLocalHistoryLimit(Number(value))">
        <n-radio-button v-for="limit in LOCAL_HISTORY_LIMITS" :key="limit" :value="limit">
          {{ t('mobile.historyLimitOption', { count: limit }) }}
        </n-radio-button>
      </n-radio-group>
    </div>
    <div class="field">
      <span>{{ t('interface.hideRareTags') }}</span>
      <n-switch size="small" :value="hideRareTags" @update:value="setHideRareTags" />
    </div>
  </div>
</template>
