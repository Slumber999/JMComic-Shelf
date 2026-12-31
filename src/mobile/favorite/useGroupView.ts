import { computed, h, ref, watch, type Ref } from 'vue'
import { NButton, NInput, useDialog, useMessage } from 'naive-ui'
import { commands } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { useUndoMessage } from '../../useUndoMessage.ts'
import { useFavoriteGroups, type FavoriteGroupMeta } from '../useFavoriteGroups.ts'
import { usePageLayer } from '../useNavStack.ts'
import type { useSelection } from '../useSelection.ts'

interface GroupViewOptions {
  selection: ReturnType<typeof useSelection>
  busy: Readonly<Ref<boolean>>
  orderedSelection: () => number[]
  groupMetaFor: (ids: number[]) => Record<string, FavoriteGroupMeta>
  scrollToTop: () => void
  showGroups: () => void
}

export function useGroupView(options: GroupViewOptions) {
  const { busy, orderedSelection, groupMetaFor, scrollToTop } = options
  const { selecting, selectedCount, selectedIds, exit } = options.selection
  const { t } = useI18n()
  const store = useStore()
  const dialog = useDialog()
  const message = useMessage()
  const showUndo = useUndoMessage()

  /// 收藏分组：完全本地（localStorage），只引用 comicId，不参与收藏夹的内容与顺序
  const {
    groups,
    findFavoriteGroup,
    createFavoriteGroup,
    renameFavoriteGroup,
    removeGroupWithUndo,
    addComicsToGroup,
    removeMembersWithUndo,
    setGroupMeta,
  } = useFavoriteGroups()
  const groupViewOpen = ref(false)
  const activeGroupId = ref('')
  const activeGroup = computed(() =>
    activeGroupId.value === '' ? undefined : findFavoriteGroup(activeGroupId.value),
  )
  /// 组内漫画直接用建组/加入时记下的标题、作者快照渲染，不请求服务端
  const groupComics = computed(() => {
    const group = activeGroup.value
    if (group === undefined) {
      return []
    }
    return group.comicIds.map((comicId) => {
      const meta = group.meta[String(comicId)]
      return {
        id: comicId,
        name: meta?.name ?? `JM${comicId}`,
        author: meta?.author ?? '',
      }
    })
  })

  usePageLayer(groupViewOpen, closeGroupView)

  watch(groupViewOpen, (open) => {
    if (open) {
      return
    }
    // 退出分组视图：清掉选中与当前分组
    activeGroupId.value = ''
    exit()
  })

  function openGroup(groupId: string) {
    if (busy.value || selecting.value) {
      return
    }
    exit()
    activeGroupId.value = groupId
    groupViewOpen.value = true
    void backfillGroupMeta(groupId)
    scrollToTop()
  }

  /// 老分组（或建组时不在当前页的漫画）没有标题/作者快照：用本地收藏索引补上并落盘，
  /// 索引是本地文件，不联网。补不到的先用「JM号」占位。
  async function backfillGroupMeta(groupId: string) {
    const group = findFavoriteGroup(groupId)
    if (group === undefined || store.userProfile === undefined) {
      return
    }
    const missing = group.comicIds.filter((id) => group.meta[String(id)] === undefined)
    if (missing.length === 0) {
      return
    }
    const index = await commands.getFavoritesIndex(0)
    if (index === null || index.comics === undefined) {
      return
    }
    const byId = new Map(index.comics.map((comic) => [comic.id, comic]))
    const patch: Record<string, { name: string; author: string }> = {}
    for (const comicId of missing) {
      const hit = byId.get(comicId)
      if (hit !== undefined) {
        patch[String(comicId)] = { name: hit.name, author: hit.author }
      }
    }
    if (Object.keys(patch).length === 0) {
      return
    }
    setGroupMeta(groupId, patch)
  }

  function closeGroupView() {
    if (!groupViewOpen.value) {
      return
    }
    groupViewOpen.value = false
    scrollToTop()
  }

  /// 创建 / 重命名共用一个输入弹窗：默认值预填，确认时去掉首尾空格
  function promptGroupName(
    title: string,
    initial: string,
    confirmText: string,
    onConfirm: (name: string) => void,
  ) {
    let name = initial
    dialog.warning({
      title,
      content: () =>
        h(NInput, {
          defaultValue: initial,
          maxlength: 24,
          placeholder: t('favorite.groups.namePlaceholder'),
          'onUpdate:value': (value: string) => {
            name = value
          },
        }),
      positiveText: confirmText,
      negativeText: t('common.cancel'),
      onPositiveClick: () => {
        const trimmed = name.trim()
        if (trimmed === '') {
          message.warning(t('favorite.groups.nameEmpty'))
          return false
        }
        onConfirm(trimmed)
        return true
      },
    })
  }

  /// 把当前选中的漫画收进新分组：只写本地，收藏夹内容与顺序都不变
  function createGroupFromSelection() {
    if (selectedCount.value === 0 || busy.value) {
      return
    }
    const comicIds = orderedSelection()
    const defaultName = t('favorite.groups.defaultName', { n: groups.value.length + 1 })
    promptGroupName(
      t('favorite.groups.createTitle'),
      defaultName,
      t('favorite.groups.create'),
      (name) => {
        createFavoriteGroup(name, comicIds, groupMetaFor(comicIds))
        // 建完顺手展开抽屉，能立刻看到新分组的四宫格
        options.showGroups()
        message.success(t('favorite.groups.createSuccess', { name, count: comicIds.length }))
        exit()
      },
    )
  }

  /// 添加到已有分组：弹分组列表，点哪个就追加进哪个，重复的跳过并报本数
  function openAddToGroup() {
    if (selectedCount.value === 0 || busy.value) {
      return
    }
    if (groups.value.length === 0) {
      createGroupFromSelection()
      return
    }
    const comicIds = orderedSelection()
    const picker = dialog.warning({
      title: t('favorite.groups.addTitle'),
      content: () =>
        h(
          'div',
          { style: 'display:flex;flex-direction:column;gap:6px' },
          groups.value.map((group) =>
            h(
              'button',
              {
                type: 'button',
                style:
                  'padding:8px 10px;border:1px solid #eee;border-radius:10px;background:#fafafa;color:#333;font-size:13px;text-align:left',
                onClick: () => {
                  const result = addComicsToGroup(group.id, comicIds, groupMetaFor(comicIds))
                  picker.destroy()
                  exit()
                  if (result.added === 0) {
                    message.info(
                      t('favorite.groups.addSkippedAll', {
                        name: group.name,
                        skipped: result.skipped,
                      }),
                    )
                    return
                  }
                  if (result.skipped > 0) {
                    message.success(
                      t('favorite.groups.addPartial', {
                        name: group.name,
                        added: result.added,
                        skipped: result.skipped,
                      }),
                    )
                    return
                  }
                  message.success(
                    t('favorite.groups.addDone', { name: group.name, count: result.added }),
                  )
                },
              },
              `${group.name}（${t('favorite.groups.count', { count: group.comicIds.length })}）`,
            ),
          ),
        ),
      action: () =>
        h('div', { style: 'display:flex;justify-content:flex-end;gap:8px' }, [
          h(
            NButton,
            {
              size: 'small',
              onClick: () => {
                picker.destroy()
                createGroupFromSelection()
              },
            },
            { default: () => t('favorite.new') },
          ),
          h(
            NButton,
            { size: 'small', onClick: () => picker.destroy() },
            { default: () => t('common.cancel') },
          ),
        ]),
    })
  }

  function renameActiveGroup() {
    const group = activeGroup.value
    if (group === undefined) {
      return
    }
    promptGroupName(t('favorite.groups.renameTitle'), group.name, t('favorite.groups.save'), (name) => {
      renameFavoriteGroup(group.id, name)
      message.success(t('favorite.groups.renamed', { name }))
    })
  }

  /// 删除分组只删本地记录：收藏夹里的漫画、顺序、分页都不受影响
  function deleteActiveGroup() {
    const group = activeGroup.value
    if (group === undefined) {
      return
    }
    dialog.warning({
      title: t('favorite.groups.deleteTitle'),
      content: t('favorite.groups.deleteConfirm', { name: group.name }),
      positiveText: t('favorite.groups.delete'),
      negativeText: t('common.cancel'),
      onPositiveClick: () => {
        const undo = removeGroupWithUndo(group.id)
        groupViewOpen.value = false
        if (undo) showUndo(t('favorite.groups.deleted', { name: group.name }), undo)
      },
    })
  }

  /// 移除选中：只把 comicId 从分组里去掉，漫画仍在收藏夹里
  function removeSelectedFromGroup() {
    const group = activeGroup.value
    if (group === undefined || selectedCount.value === 0 || busy.value) {
      return
    }
    const count = selectedIds.value.size
    const undo = removeMembersWithUndo(group.id, [...selectedIds.value])
    exit()
    if (undo) showUndo(t('favorite.groups.removeDone', { count }), undo)
  }

  return {
    groups, activeGroup, groupComics, groupViewOpen, openGroup, closeGroupView,
    renameActiveGroup, deleteActiveGroup, openAddToGroup, removeSelectedFromGroup,
  }
}
