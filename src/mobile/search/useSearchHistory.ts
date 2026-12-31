import { ref } from 'vue'
import { useI18n } from '../../i18n.ts'
import { useUndoMessage } from '../../useUndoMessage.ts'

/// 搜索历史与桌面同一个 key：点击复用、可清空
const HISTORY_KEY = 'search:history'
const MAX_HISTORY = 20

function readStoredHistory(): string[] {
  try {
    const raw = localStorage.getItem(HISTORY_KEY)
    const parsed: unknown = raw === null ? [] : JSON.parse(raw)
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === 'string').slice(0, MAX_HISTORY)
      : []
  } catch {
    // localStorage 不可用（隐私模式）时按没有历史处理
    return []
  }
}

export function useSearchHistory() {
  const { t } = useI18n()
  const showUndo = useUndoMessage()
  const history = ref(readStoredHistory())

  function loadHistory() {
    history.value = readStoredHistory()
  }

  function saveHistory() {
    try {
      localStorage.setItem(HISTORY_KEY, JSON.stringify(history.value))
    } catch {
      // 写不进去不影响搜索
    }
  }

  function pushHistory(value: string) {
    const trimmed = value.trim()
    if (trimmed === '') {
      return
    }
    // 读最新存储再合并：隐藏的旧搜索页不能拿过期内存数组把其它页写入的历史盖掉
    const latest = readStoredHistory()
    history.value = [trimmed, ...latest.filter((item) => item !== trimmed)].slice(0, MAX_HISTORY)
    saveHistory()
  }

  function removeHistory(value?: string) {
    const before = readStoredHistory()
    const removed = before.filter((item) => value === undefined || item === value)
    if (!removed.length) return
    history.value = value === undefined ? [] : before.filter((item) => item !== value)
    saveHistory()
    showUndo(t(value === undefined ? 'undo.historyAll' : 'undo.history'), () => {
      const latest = readStoredHistory()
      const additions = latest.filter((item) => !before.includes(item))
      history.value = [...additions, ...before.filter((item) => removed.includes(item) || latest.includes(item))].slice(0, MAX_HISTORY)
      saveHistory()
      return true
    })
  }

  return { history, loadHistory, pushHistory, removeHistory }
}
