import { h } from 'vue'
import { useMessage } from 'naive-ui'
import { t } from './i18n.ts'
import { commands } from './bindings.ts'
import { useStore } from './store.ts'

export async function removeTemporaryWithUndo(ids: number[]) {
  const store = useStore()
  const result = await commands.removeTempFavorites(ids)
  if (result.status === 'error') throw result.error
  const entries = result.data
  if (entries.length) store.tempFavoritesRevision++
  return {
    count: entries.length,
    async undo() {
      const restored = await commands.restoreTempFavorites(entries)
      if (restored.status === 'error') throw restored.error
      if (restored.data) store.tempFavoritesRevision++
      return restored.data > 0
    },
  }
}

/** 只在提示可见期间保留撤销操作，避免重复触发异步写入。 */
export function useUndoMessage() {
  const message = useMessage()
  return (text: string, undo: () => boolean | Promise<boolean>) => {
    let used = false
    async function restore() {
      if (used) return
      used = true
      toast.destroy()
      try {
        if (await undo()) {
          message.success(t('undo.done'))
          return
        }
      } catch (error) {
        console.error(error)
      }
      message.warning(t('undo.failed'))
    }
    const toast = message.info(
      () =>
        h('span', [
          text,
          h(
            'button',
            {
              type: 'button',
              style:
                'margin-left:8px;padding:6px;color:#ba5100;border:0;background:none;cursor:pointer;font-weight:600',
              onClick: restore,
            },
            t('undo.action'),
          ),
        ]),
      { duration: 5000, keepAliveOnHover: true },
    )
  }
}
