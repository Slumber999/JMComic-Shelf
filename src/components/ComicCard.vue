<script setup lang="ts">
import { enqueuePdf } from '../pdfTasks.ts'
import { computed, h, ref } from 'vue'
import { NDropdown, NInput, useDialog, useMessage, type DropdownOption } from 'naive-ui'
import { showError } from '../errors.ts'
import { commands } from '../bindings.ts'
import { openComicDetail } from '../openComicDetail.ts'
import { useStore } from '../store.ts'
import { getProgress } from '../reader/progress.ts'
import { useFavoriteGroups } from '../mobile/useFavoriteGroups.ts'
import { refreshFavoriteFolders } from '../favoriteFolders.ts'
import FavoriteButton from './FavoriteButton.vue'
import GridCover from './GridCover.vue'
import BookmarkIcon from './BookmarkIcon.vue'
import { PhCheck } from '@phosphor-icons/vue'
import { useI18n } from '../i18n.ts'
import { useConfirmWholeComic } from '../confirmWholeComic.ts'

const store = useStore()
const { t } = useI18n()
const confirmWholeComic = useConfirmWholeComic()

const props = withDefaults(
  defineProps<{
    comicId: number
    comicTitle: string
    comicAuthor: string
    comicDownloaded: boolean
    comicDownloadDir: string
    isFavorite?: boolean
    hideBookmark?: boolean
    selectable?: boolean
    localComic?: import('../bindings.ts').Comic
    local?: boolean
    selected?: boolean
    picking?: boolean
  }>(),
  { isFavorite: undefined },
)

const emit = defineEmits<{
  favoriteChanged: []
  select: [multi: boolean]
  read: []
  detail: []
  delete: []
  page: []
}>()
const dialog = useDialog()
const message = useMessage()
const { groups, createFavoriteGroup, addComicsToGroup } = useFavoriteGroups()
const pos = ref<{ x: number; y: number }>()
const progress = computed(() => getProgress(props.comicId))
function dismissMenu(event: KeyboardEvent) {
  if (!pos.value) return
  event.stopPropagation()
  pos.value = undefined
}
function context(event: MouseEvent) {
  ;(event.currentTarget as HTMLElement).focus({ preventScroll: true })
  pos.value = { x: event.clientX, y: event.clientY }
  void refreshFavoriteFolders()
}
function detail() {
  if (props.local) emit('detail')
  else void openComicDetail(props.comicId)
}
function click(event: MouseEvent | KeyboardEvent) {
  if (props.selectable && (props.picking || event.ctrlKey || event.metaKey)) emit('select', true)
  else detail()
}
function options(favorites: DropdownOption[]): DropdownOption[] {
  const line = (key: string) => ({ type: 'divider' as const, key })
  const list: DropdownOption[] = [
    { key: 'read', label: t(progress.value ? 'comic.continue' : 'comic.read'), disabled: openingReader.value },
    { key: 'detail', label: t('desktop.details') },
    line('a'),
    { key: 'favorite', label: t('favoriteButton.titleFavorite'), children: favorites },
    {
      key: 'groups',
      label: t('favorite.groups.addTo'),
      children: [
        ...groups.value.map((g) => ({ key: 'group:' + g.id, label: g.name })),
        { key: 'new', label: t('favorite.groups.create') },
      ],
    },
  ]
  if (props.selectable)
    list.push(
      { key: 'choose', label: t('desktop.choose') },
      { key: 'page', label: t('desktop.selectPage') },
    )
  list.push(
    line('b'),
    { key: 'download', label: t('common.download') },
    { key: 'cbz', label: t('downloaded.exportCbz') },
    { key: 'pdf', label: t('downloaded.exportPdf') },
    line('c'),
    { key: 'title', label: t('desktop.copyTitle') },
    { key: 'id', label: t('desktop.copyId') },
  )
  if (props.comicDownloadDir) list.push({ key: 'open', label: t('desktop.openFolder') })
  if (props.local) list.push(line('d'), { key: 'delete', label: t('downloaded.delete') })
  return list
}
async function act(key: string, favorite: (key: string) => Promise<void>) {
  pos.value = undefined
  const id = props.comicId
  const meta = { [id]: { name: props.comicTitle, author: props.comicAuthor } }
  try {
    switch (key) {
      case 'detail':
        return detail()
      case 'read':
        return props.local ? emit('read') : readComic()
      case 'choose':
        return emit('select', false)
      case 'page':
        return emit('page')
      case 'delete':
        return emit('delete')
      case 'open':
        return await showComicDownloadDirInFileManager()
      case 'download':
        return downloadComic()
      case 'cbz':
        return exportCbzWithoutDownload()
      case 'pdf': {
        const book = props.localComic && props.comicDownloaded ? props.localComic : { id, name: props.comicTitle }
        message.info(t('exportProgress.pdfQueued'))
        const result = await enqueuePdf(book)
        if (result.status === 'error') return showError(result.error)
        message.success(t('mobile.pdfExported', { count: 1 }))
        return
      }
      case 'title':
      case 'id':
        await navigator.clipboard.writeText(key === 'title' ? props.comicTitle : String(id))
        message.success(t('common.copied'))
        return
      case 'new': {
        let name = ''
        dialog.create({
          title: t('favorite.groups.create'),
          content: () =>
            h(NInput, {
              placeholder: t('favorite.groups.namePlaceholder'),
              'onUpdate:value': (v: string) => (name = v),
            }),
          positiveText: t('common.confirm'),
          negativeText: t('common.cancel'),
          onPositiveClick: () => {
            if (!name.trim()) return false
            createFavoriteGroup(name, [id], meta)
          },
        })
        return
      }
    }
    if (key.startsWith('group:')) {
      const group = groups.value.find((g) => g.id === key.slice(6))
      if (group)
        message.info(t('favorite.groups.addPartial', { name: group.name, ...addComicsToGroup(group.id, [id], meta) }))
    } else await favorite(key)
  } catch (error) {
    message.error(String(error))
  }
}

/// 正在打开阅读器：同一个目标打开过程中按钮禁用 + spinner
const openingReader = computed(() => store.isOpeningReader({ comicId: props.comicId }))

function downloadComic() {
  void confirmWholeComic(props.comicId, 'download', startDownload)
}

/// 免下载直出 cbz：图片在内存里取回、还原后直接打包，不落下载目录
function exportCbzWithoutDownload() {
  void confirmWholeComic(props.comicId, 'export', startExportCbz)
}

async function startDownload() {
  const result = await commands.downloadComic(props.comicId)
  if (result.status === 'error') {
    showError(result.error)
    return
  }
  message.success(t('desktop.sent'))
}

async function startExportCbz() {
  message.info(t('mobile.exportStarted'))
  const result = await commands.exportCbzWithoutDownload([props.comicId])
  if (result.status === 'error') {
    showError(result.error)
  }
}

function readComic() {
  // 没下载过也能开：后端会走在线阅读
  // 打开过程中再点直接忽略（store 里也按目标去重，双保险）
  if (openingReader.value) {
    return
  }
  void store.openReader({ comicId: props.comicId })
}

async function showComicDownloadDirInFileManager() {
  const result = await commands.showPathInFileManager(props.comicDownloadDir)
  if (result.status === 'error') {
    console.error(result.error)
  }
}
</script>

<template>
  <div
    class="book-card"
    :class="{ marked: selected }"
    tabindex="0"
    role="button"
    aria-haspopup="menu"
    :aria-pressed="picking ? selected : undefined"
    @keydown.enter.self.stop.prevent="!pos && click($event)"
    @keydown.space.self.stop.prevent="!pos && click($event)"
    @contextmenu.stop.prevent="context"
    @click.stop="click"
    @keydown.esc="dismissMenu">
    <div class="relative">
      <GridCover :id="comicId" :dir="comicDownloadDir" :title="comicTitle" />
      <PhCheck v-if="selected" class="mark left-1" :size="16" weight="bold" />
      <BookmarkIcon v-if="!hideBookmark && store.isBookmarked(comicId, isFavorite)" filled class="cover-bookmark" />
      <span
        v-if="progress"
        class="progress"
        :style="{ width: Math.min(100, (100 * (progress.chapter + 1)) / Math.max(1, progress.totalChapters)) + '%' }" />
    </div>
    <strong :title="comicTitle">{{ comicTitle }}</strong>
    <small :title="comicAuthor">{{ comicAuthor }}</small>
    <FavoriteButton
      :comic="localComic"
      :author="comicAuthor"
      :comic-id="comicId"
      :is-favorite="isFavorite"
      show-temp
      @favorite-changed="emit('favoriteChanged')"
      v-slot="{ options: favorites, select }">
      <n-dropdown
        v-if="pos"
        trigger="manual"
        :x="pos.x"
        :y="pos.y"
        show
        size="small"
        :options="options(favorites)"
        :on-clickoutside="() => (pos = undefined)"
        @select="(key: string) => act(key, select)" />
    </FavoriteButton>
  </div>
</template>
<style scoped>
.book-card {
  position: relative;
  min-width: 0;
  cursor: pointer;
  border-radius: 8px;
  padding: 4px;
  border: 1px solid #efefef;
  transition: background 0.15s, border-color 0.15s;
  user-select: none;
}
.book-card:hover {
  background: #fffcf8;
  border-color: #efc7a6;
}
.book-card:focus-visible {
  outline: 2px solid #e47821;
  outline-offset: -2px;
}
.book-card.marked {
  border-color: #ff841a;
  background: #fff4e8;
}
.book-card strong {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
  font-size: 14px;
  line-height: 1.4;
  margin-top: 5px;
}
.book-card small {
  display: block;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-size: 12px;
  color: #70757d;
}
.mark {
  position: absolute;
  top: 5px;
  pointer-events: none;
  padding: 2px;
  border-radius: 6px;
  background: #ed7416;
  color: white;
}
.progress {
  position: absolute;
  bottom: 0;
  height: 2px;
  background: #ff8b23;
  pointer-events: none;
}
</style>
