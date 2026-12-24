<script setup lang="ts">
import { NButton, NButtonGroup } from 'naive-ui'
import { useI18n } from '../i18n.ts'

defineProps<{ disabled: boolean }>()
const emit = defineEmits<{ pdf: []; cbz: [] }>()
const { t } = useI18n()
</script>
<template>
  <n-button-group size="small">
    <n-button type="primary" :disabled="disabled" @click="emit('cbz')">{{ t('downloaded.exportCbz') }}</n-button>
    <n-button type="primary" :disabled="disabled" @click="emit('pdf')">{{ t('downloaded.exportPdf') }}</n-button>
  </n-button-group>
</template>
