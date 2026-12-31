import { h, ref } from 'vue'
import { useMenuEscape } from '../desktopOverlay.ts'
import { NInput, useDialog, useMessage, type DropdownOption } from 'naive-ui'
import { refreshFavoriteFolders } from '../favoriteFolders.ts'
import { useI18n } from '../i18n.ts'
import { useFavoriteGroups } from '../mobile/useFavoriteGroups.ts'

type Book = { id: number; name: string; author: string }
type FavoriteAction = (key: string) => Promise<void>

export function useComicContextMenu() {
  const { t } = useI18n()
  const dialog = useDialog()
  const message = useMessage()
  const { groups, createFavoriteGroup, addComicsToGroup } = useFavoriteGroups()
  const pos = ref<{ x: number; y: number }>()

  function closeMenu() {
    pos.value = undefined
  }

  function openMenu(event: MouseEvent) {
    event.preventDefault()
    event.stopPropagation()
    pos.value = { x: event.clientX, y: event.clientY }
    void refreshFavoriteFolders()
  }

  useMenuEscape(() => !!pos.value, closeMenu)

  function favoriteOptions(favorites: DropdownOption[]): DropdownOption[] {
    return [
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
  }

  function copyOptions(): DropdownOption[] {
    return [
      { key: 'title', label: t('desktop.copyTitle') },
      { key: 'id', label: t('desktop.copyId') },
    ]
  }

  async function handleSharedAction(key: string, book: Book, favorite: FavoriteAction) {
    const { id } = book
    const meta = { [id]: { name: book.name, author: book.author } }
    switch (key) {
      case 'title':
      case 'id':
        await navigator.clipboard.writeText(key === 'title' ? book.name : String(id))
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
  }

  return { pos, openMenu, closeMenu, favoriteOptions, copyOptions, handleSharedAction }
}
