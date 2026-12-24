<script setup lang="ts">
import { Comic, commands } from '../../../bindings.ts'
import { showError } from '../../../errors.ts'
import { useStore } from '../../../store.ts'
import ComicCard from '../../../components/ComicCard.vue'
import { ref } from 'vue'
import { useDialog, useMessage } from 'naive-ui'
import { useI18n } from '../../../i18n.ts'

const store = useStore()
const { t } = useI18n()

const props = withDefaults(
  defineProps<{
    comic: Comic
    fromExportDir?: boolean
    checkboxChecked: (comic: Comic) => boolean
    picking: boolean
  }>(),
  { fromExportDir: false },
)

const emit = defineEmits<{ read: [comic: Comic]; deleted: [comic: Comic]; select: [multi: boolean]; page: [] }>()

function pickComic() {
  store.pickComic(props.comic)
}

/// 删除这一本：磁盘目录直接没了、不进回收站，所以先弹确认
const dialog = useDialog()
const message = useMessage()
const deleting = ref<boolean>(false)

function confirmDeleteComic() {
  if (deleting.value) {
    return
  }
  dialog.warning({
    title: t('downloaded.deleteTitle'),
    content: t('downloaded.deleteConfirm', { name: props.comic.name }),
    positiveText: t('downloaded.delete'),
    negativeText: t('common.cancel'),
    onPositiveClick: async () => {
      await deleteComicDir()
    },
  })
}

/// 调后端删掉这本在「下载目录 / 导出目录」里的文件夹，成功后让本地库存页重新扫盘
async function deleteComicDir() {
  deleting.value = true
  try {
    const result = await commands.deleteLocalComic(props.comic.id, store.localLibrarySource)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    message.success(t('downloaded.deleteSuccess', { name: props.comic.name }))
    emit('deleted', props.comic)
  } finally {
    deleting.value = false
  }
}
</script>
<template>
  <ComicCard
    hide-bookmark
    :comic-id="comic.id"
    :comic-title="comic.name"
    :comic-author="comic.author.join(' / ')"
    :comic-downloaded="!fromExportDir"
    :comic-download-dir="comic.comicDownloadDir ?? ''"
    :is-favorite="comic.is_favorite || undefined"
    local
    :local-comic="comic"
    selectable
    :picking="picking"
    :selected="checkboxChecked(comic)"
    @detail="pickComic"
    @read="emit('read', comic)"
    @delete="confirmDeleteComic"
    @select="emit('select', $event)"
    @page="emit('page')" />
</template>
