<script setup lang="ts">
import { PhTag } from '@phosphor-icons/vue'
import { useTagLibrary } from '../search/useFavoriteTags.ts'
import { computed, h } from 'vue'
import { showError } from '../errors.ts'
import { DropdownOption, NButton, NDropdown, NIcon, useMessage } from 'naive-ui'
import { commands } from '../bindings.ts'
import type { Comic } from '../bindings.ts'
import { favoriteFolders, refreshFavoriteFolders } from '../favoriteFolders.ts'
import { useStore } from '../store.ts'
import IconButton from './IconButton.vue'
import BookmarkIcon from './BookmarkIcon.vue'
import { useI18n } from '../i18n.ts'

/// variant: 'icon' 用于漫画卡片，'button' 用于阅读器工具栏
const props = withDefaults(
  defineProps<{
    comicId: number
    readerWindow?: boolean
    isFavorite?: boolean
    variant?: 'icon' | 'button'
    showTemp?: boolean
    comic?: Comic
    author?: string
  }>(),
  { isFavorite: undefined, variant: 'icon', showTemp: false, comic: undefined },
)

const emit = defineEmits<{ favoriteChanged: [] }>()

const store = useStore()
const tagLibrary = useTagLibrary()
const { t } = useI18n()
const message = useMessage()

const isFavoriteNow = computed(() => store.isBookmarked(props.comicId, props.isFavorite))
const favoriteTitle = computed(() =>
  isFavoriteNow.value ? t('favoriteButton.titleFavorited') : t('favoriteButton.titleFavorite'),
)

const favoriteOptions = computed<DropdownOption[]>(() => {
  const options: DropdownOption[] = [
    isFavoriteNow.value
      ? { label: t('favoriteButton.remove'), key: 'remove' }
      : { label: t('favoriteButton.addToAll'), key: 'add' },
  ]

  options.push(
    ...favoriteFolders.value.map((folder) => ({
      label: t('favoriteButton.addToFolder', { name: folder.name }),
      key: `folder:${folder.FID}`,
    })),
  )

  if (props.showTemp) {
    options.push({ label: t('favoriteButton.tempFolder'), key: 'temp' })
  }

  options.push(
    { type: 'divider', key: 'tag-divider' },
    { key: 'favorite-tags', label: t('tagPicker.title'), icon: () => h(PhTag, { size: 16 }) },
  )
  return options
})

/// 列表走共享缓存，后台刷新
function onFavoriteDropdownShow(show: boolean) {
  if (show) {
    void refreshFavoriteFolders()
  }
}

async function onFavoriteSelect(key: string) {
  // 临时收藏夹是纯本地的：未登录也允许，先于登录检查处理
  if (key === 'temp') {
    let comic = props.comic
    if (comic === undefined) {
      const detail = await commands.getComic(props.comicId)
      if (detail.status === 'error') {
        showError(detail.error)
        return
      }
      comic = detail.data
    }
    const result = await commands.addTempFavorite(comic)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    message.success(t('favoriteButton.addedToTemp'))
    emit('favoriteChanged')
    return
  }

  // 独立阅读器没有主窗口的登录状态，打开时确认当前账号。
  if (key === 'favorite-tags' && props.readerWindow) {
    const profile = await commands.getUserProfile()
    if (profile.status === 'error') return showError(profile.error)
    store.userProfile = profile.data
  }
  if (store.userProfile === undefined) {
    message.warning(t('favoriteButton.needLogin'))
    return
  }

  if (key === 'favorite-tags') {
    tagLibrary.panel = {
      kind: 'picker',
      comicId: props.comicId,
      tags: props.comic?.tags,
      author: props.comic?.author?.length ? props.comic.author : props.author,
    }
    return
  }

  if (key === 'add' || key === 'remove') {
    const result = await commands.toggleFavorite(props.comicId)
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
      return
    }
    store.favoriteChanges.set(props.comicId, key === 'add')
    message.success(key === 'add' ? t('favoriteButton.addedToAll') : t('favoriteButton.removed'))
    emit('favoriteChanged')
    return
  }

  if (key.startsWith('folder:')) {
    const folderId = key.slice('folder:'.length)

    if (!isFavoriteNow.value) {
      const favoriteResult = await commands.toggleFavorite(props.comicId)
      if (favoriteResult.status === 'error') {
        console.error(favoriteResult.error)
        showError(favoriteResult.error)
        return
      }
      store.favoriteChanges.set(props.comicId, true)
    }

    const moveResult = await commands.moveFavoriteToFolder(props.comicId, folderId)
    if (moveResult.status === 'error') {
      console.error(moveResult.error)
      showError(moveResult.error)
      return
    }

    const folder = favoriteFolders.value.find((item) => item.FID === folderId)
    message.success(t('favoriteButton.added', { name: folder?.name ?? folderId }))
    emit('favoriteChanged')
  }
}
</script>

<template>
  <slot v-if="$slots.default" :options="favoriteOptions" :select="onFavoriteSelect" :refresh="onFavoriteDropdownShow" />
  <n-dropdown
    v-else
    trigger="click"
    :options="favoriteOptions"
    :show-arrow="false"
    @select="onFavoriteSelect"
    @update:show="onFavoriteDropdownShow">
    <slot name="trigger" :favorited="isFavoriteNow">
      <span>
        <IconButton v-if="variant === 'icon'" :title="favoriteTitle">
          <BookmarkIcon :filled="isFavoriteNow" :style="{ color: isFavoriteNow ? '#ff7900' : undefined }" />
        </IconButton>
        <n-button v-else size="small" :title="favoriteTitle">
          <template #icon>
            <n-icon size="18">
              <BookmarkIcon :filled="isFavoriteNow" :style="{ color: isFavoriteNow ? '#ff7900' : undefined }" />
            </n-icon>
          </template>
        </n-button>
      </span>
    </slot>
  </n-dropdown>
</template>
