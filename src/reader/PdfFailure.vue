<script setup lang="ts">
import { ref } from 'vue'
import { commands, type ReaderChapter } from '../bindings.ts'
import { useI18n } from '../i18n.ts'
import { showError } from '../errors.ts'

const props = defineProps<{ chapter: ReaderChapter }>()
const emit = defineEmits<{ online: [chapter: ReaderChapter, token: number] }>()
const { t } = useI18n()
const busy = ref(false)

async function switchSource() {
  const chapter = props.chapter
  if (busy.value || (!chapter.pdf && !chapter.cbz) || chapter.chapterId <= 0) return
  busy.value = true
  try {
    const result = await commands.readerOnlineToken(chapter.chapterId)
    if (result.status === 'ok') emit('online', chapter, result.data)
    else showError(result.error)
  } finally {
    busy.value = false
  }
}
</script>
<template>
  <div class="pdf-failure" @click.stop @touchstart.stop @touchend.stop>
    <span>{{ t(chapter.cbz ? 'reader.cbzFailed' : 'reader.pdfFailed') }}</span>
    <button v-if="chapter.chapterId > 0" type="button" :disabled="busy" @click="switchSource">
      {{ t('reader.pdfOnline') }}
    </button>
  </div>
</template>
<style scoped>
.pdf-failure {
  display: grid;
  justify-items: center;
  text-align: center;
  gap: 10px;
  font-size: 13px;
  color: #888;
}
button {
  pointer-events: auto;
  background: #fff1e5;
  color: #b34d00;
  border: 0;
  border-radius: 9px;
  padding: 10px 16px;
  cursor: pointer;
}
</style>
