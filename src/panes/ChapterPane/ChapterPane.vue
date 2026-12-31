<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { showError } from '../../errors.ts'
import { commands } from '../../bindings.ts'
import { useStore } from '../../store.ts'
import { PhBookOpen, PhChatCircleDots, PhFolderOpen } from '@phosphor-icons/vue'
import IconButton from '../../components/IconButton.vue'
import AuthorLinks from '../../components/AuthorLinks.vue'
import TagLinks from '../../components/TagLinks.vue'
import NovelDetail from './components/NovelDetail.vue'
import CommentDrawer from '../../reader/CommentDrawer.vue'
import type { CommentTarget } from '../../comments/useComments.ts'
import ChapterDownloadPanel from './components/ChapterDownloadPanel.vue'
import ChapterExportPanel from './components/ChapterExportPanel.vue'
import FavoriteButton from '../../components/FavoriteButton.vue'
import { useComicContextMenu } from '../../components/useComicContextMenu.ts'
import { NButton, NDropdown, NEmpty, NIcon, useMessage, type DropdownOption } from 'naive-ui'
import { localCoverUrl } from '../../reader/protocol.ts'
import { getProgress, progressLabel } from '../../reader/progress.ts'
import { useI18n } from '../../i18n.ts'
import { openReaderForComic } from '../../reader/localReader.ts'
import { openComicDetail } from '../../openComicDetail.ts'

export type ChapterPaneMode = 'download' | 'export'

const store = useStore()
const { t } = useI18n()
const message = useMessage()

const single = computed(() => store.pickedComic?.chapterInfos.length === 1)
const chapterPaneMode = ref<ChapterPaneMode>('download')

/// 详情下半区在章节操作和评论之间切换，保留勾选状态。
const commentsShowing = ref<boolean>(false)
const commentTarget = computed<CommentTarget | undefined>(() =>
  store.pickedComic === undefined ? undefined : { kind: 'comic', id: store.pickedComic.id },
)
/// 评论区的章节表：详情页有完整章节列表（带 chapterId），可直接切到任意一话
const commentChapters = computed(() =>
  (store.pickedComic?.chapterInfos ?? []).map((info) => ({ title: info.chapterTitle, id: info.chapterId })),
)
/// 默认看读到的那一话；没有进度就是第 1 话
const commentChapterIndex = computed(() => {
  const comic = store.pickedComic
  return comic === undefined ? 0 : (getProgress(comic.id)?.chapter ?? 0)
})

/// 点禁漫号复制，方便贴到浏览器或反馈里
async function copyComicId() {
  const id = store.pickedComic?.id
  if (id === undefined) {
    return
  }
  try {
    await navigator.clipboard.writeText(String(id))
    message.success(t('common.copied'))
  } catch {
    message.error(t('common.copyFailed'))
  }
}

watch(
  () => store.pickedComic,
  () => {
    closeMenu()
    commentsShowing.value = false
    chapterPaneMode.value = 'download'
  },
)

async function reloadPickedComic() {
  if (store.pickedComic === undefined) {
    return
  }
  await openComicDetail(store.pickedComic.id)
}

/// 上次读到哪儿（有进度时按钮就显示「继续阅读」）
const progressText = computed(() => {
  const comic = store.pickedComic
  if (comic === undefined) {
    return ''
  }
  const progress = getProgress(comic.id)
  return progress === undefined ? '' : progressLabel(progress)
})
const readTitle = computed(() =>
  progressText.value === '' ? t('comic.openReader') : t('comic.continueReading', { title: progressText.value }),
)
/// 这本漫画的阅读器是不是正在打开：按钮转圈 + 禁用，连点只走一次
const openingReader = computed(() =>
  store.pickedComic === undefined ? false : store.isOpeningReader({ comicId: store.pickedComic.id }),
)

/// 阅读：和本地库存卡片走同一个入口——下载过 / 导出过 cbz 就先本地读，都没有才在线读；
/// 阅读器自己会恢复到上次读到的位置
async function readComic() {
  const comic = store.pickedComic
  if (comic === undefined || openingReader.value) {
    return
  }
  await openReaderForComic(comic)
}

async function showComicDownloadDirInFileManager() {
  if (store.pickedComic === undefined) {
    return
  }

  const comicDownloadDir = store.pickedComic.comicDownloadDir
  if (comicDownloadDir === undefined || comicDownloadDir === null) {
    message.warning(t('comic.dirUndefined'))
    return
  }

  const result = await commands.showPathInFileManager(comicDownloadDir)
  if (result.status === 'error') {
    showError(result.error)
  }
}

const downloadPanel = ref<InstanceType<typeof ChapterDownloadPanel>>()
const exportPanel = ref<InstanceType<typeof ChapterExportPanel>>()
const { pos, openMenu, closeMenu, favoriteOptions, copyOptions, handleSharedAction } = useComicContextMenu()

function openContextMenu(event: MouseEvent) {
  if (!store.pickedComic || store.pickedNovel || event.defaultPrevented) return
  if (event.target instanceof Element && event.target.closest('input, textarea, [contenteditable="true"]')) return
  const selection = window.getSelection()
  if (selection && !selection.isCollapsed && selection.containsNode(event.target as Node, true)) return
  openMenu(event)
}
defineExpose({ openContextMenu })

function menuOptions(favorites: DropdownOption[]): DropdownOption[] {
  const options: DropdownOption[] = [
    { key: 'read', label: t(progressText.value ? 'comic.continue' : 'comic.read'), disabled: openingReader.value },
    { key: 'comments', label: t(commentsShowing.value ? 'desktop.backToChapters' : 'common.comments') },
    { type: 'divider', key: 'library' },
    ...favoriteOptions(favorites),
    { type: 'divider', key: 'tasks' },
  ]
  const download = downloadPanel.value
  const exporting = exportPanel.value
  if (download) {
    options.push({ key: 'download', label: download.actionLabel, disabled: !download.canDownload })
  }
  if (exporting) {
    options.push(
      { key: 'cbz', label: t('downloaded.exportCbz'), disabled: !exporting.canExport },
      { key: 'pdf', label: t('downloaded.exportPdf'), disabled: !exporting.canExport },
    )
  }
  options.push({ type: 'divider', key: 'info' }, ...copyOptions())
  if (store.pickedComic?.comicDownloadDir) options.push({ key: 'open', label: t('desktop.openFolder') })
  return options
}

async function selectAction(key: string, favorite: (key: string) => Promise<void>) {
  closeMenu()
  const comic = store.pickedComic
  if (!comic) return
  try {
    switch (key) {
      case 'read': return await readComic()
      case 'comments':
        commentsShowing.value = !commentsShowing.value
        return
      case 'open': return await showComicDownloadDirInFileManager()
      case 'download': return await downloadPanel.value?.downloadCheckedChapters()
      case 'cbz': return await exportPanel.value?.exportCbz()
      case 'pdf': return await exportPanel.value?.exportPdf()
    }
    await handleSharedAction(key, { id: comic.id, name: comic.name, author: comic.author.join(' / ') }, favorite)
  } catch (error) {
    message.error(String(error))
  }
}
</script>

<template>
  <div class="h-full flex flex-col box-border">
    <!-- 小说详情和漫画共用这个页签：选中的是小说就整页换成小说详情 -->
    <novel-detail v-if="store.pickedNovel !== undefined" :novel="store.pickedNovel" />
    <n-empty v-else-if="store.pickedComic === undefined" :description="t('comic.selectComic')" />
    <template v-else>
      <div class="flex p-2 shrink-0">
        <img
          class="w-32 h-45 rounded-md mr-3 object-cover shrink-0"
          :src="localCoverUrl(store.pickedComic.id, store.pickedComic.comicDownloadDir)"
          alt=""
          referrerpolicy="no-referrer" />
        <div class="flex flex-col w-full min-w-0">
          <span data-search-text="comic" class="font-bold text-lg line-clamp-2" :title="store.pickedComic.name">
            {{ store.pickedComic.name }}
          </span>
          <div class="flex items-center gap-2">
            <author-links class="text-red" :author="store.pickedComic.author" />
            <!-- 禁漫号：靠右显示，便于复制到浏览器或反馈时引用 -->
            <span
              class="ml-auto cursor-pointer text-xs text-gray-500 transition-colors hover:text-blue-5"
              :title="t('common.clickToCopy')"
              @click="copyComicId">
              JM{{ store.pickedComic.id }}
            </span>
          </div>
          <span class="text-gray"><tag-links :tags="store.pickedComic.tags" /></span>
        </div>
      </div>
      <div class="flex items-center gap-2 p-3 border-b border-gray-1 shrink-0">
        <n-button
          size="small"
          type="primary"
          class="min-w-32"
          :title="readTitle"
          :loading="openingReader"
          :disabled="openingReader"
          @click="readComic">
          <template #icon>
            <n-icon>
              <PhBookOpen />
            </n-icon>
          </template>
          {{ progressText === '' ? t('comic.read') : t('comic.continue') }}
        </n-button>
        <span v-if="progressText !== ''" class="text-xs text-gray-500 truncate" :title="progressText">
          {{ progressText }}
        </span>
        <FavoriteButton
          :comic-id="store.pickedComic.id"
          :comic="store.pickedComic"
          :is-favorite="store.pickedComic.is_favorite"
          variant="button"
          @favorite-changed="reloadPickedComic" />
        <!-- 评论入口：就在收藏按钮右边 -->
        <n-button
          size="small"
          :type="commentsShowing ? 'primary' : 'default'"
          :secondary="commentsShowing"
          :aria-pressed="commentsShowing"
          :title="commentsShowing ? t('desktop.backToChapters') : undefined"
          @click="commentsShowing = !commentsShowing">
          <template #icon>
            <n-icon>
              <PhChatCircleDots />
            </n-icon>
          </template>
          {{ t('common.comments') }}
        </n-button>
        <IconButton
          v-if="store.pickedComic.isDownloaded"
          class="ml-auto"
          :title="t('comic.openDownloadDir')"
          @click="showComicDownloadDirInFileManager">
          <PhFolderOpen :size="24" />
        </IconButton>
      </div>
      <div v-show="!commentsShowing" :class="single ? 'flex items-center justify-end py-3' : 'flex flex-col flex-1 min-h-0'">
        <ChapterDownloadPanel
          ref="downloadPanel"
          v-if="single || chapterPaneMode === 'download'"
          :class="single ? '' : 'min-h-0 flex-1'"
          v-model:chapter-pane-mode="chapterPaneMode"
          :reload="reloadPickedComic" />
        <ChapterExportPanel
          ref="exportPanel"
          v-if="single || chapterPaneMode === 'export'"
          :class="single ? '' : 'min-h-0 flex-1'"
          v-model:chapter-pane-mode="chapterPaneMode"
          :reload="reloadPickedComic" />
      </div>
      <FavoriteButton
        :comic-id="store.pickedComic.id"
        :comic="store.pickedComic"
        :is-favorite="store.pickedComic.is_favorite"
        show-temp
        @favorite-changed="reloadPickedComic"
        v-slot="{ options, select }">
        <n-dropdown
          v-if="pos"
          trigger="manual"
          :x="pos.x"
          :y="pos.y"
          show
          size="small"
          :options="menuOptions(options)"
          :on-clickoutside="closeMenu"
          @select="(key: string) => selectAction(key, select)" />
      </FavoriteButton>
      <CommentDrawer
        v-if="commentTarget !== undefined"
        inline
        :key="commentTarget.id"
        v-model:showing="commentsShowing"
        :target="commentTarget"
        :chapters="commentChapters"
        :chapter-index="commentChapterIndex" />
    </template>
  </div>
</template>
