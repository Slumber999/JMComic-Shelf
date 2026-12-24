import { ref } from 'vue'
import { storedRecords } from './storedRecords.ts'

/// 本地阅读历史：只记漫画与章节，不记页码
/// - 存 `reader-history:<comicId>`，一漫画一条，按 lastAt 保留最近阅读的条目
export interface LocalHistoryEntry {
  comicId: number
  comicTitle: string
  chapter: number
  chapterTitle: string
  totalChapters: number
  lastAt: number
  firstAt: number
}

const KEY_PREFIX = 'reader-history:'
const LIMIT_KEY = 'view:localHistoryLimit'
export const LOCAL_HISTORY_LIMITS = [500, 1000, 1500] as const

function loadLimit(): number {
  try {
    const saved = Number(localStorage.getItem(LIMIT_KEY))
    if (LOCAL_HISTORY_LIMITS.includes(saved as (typeof LOCAL_HISTORY_LIMITS)[number])) {
      return saved
    }
  } catch {
    // 忽略读取失败
  }
  return 500
}

/// 本地历史保留上限（本），可在设置页调整
export const localHistoryLimit = ref<number>(loadLimit())

export function setLocalHistoryLimit(value: number): void {
  if (!LOCAL_HISTORY_LIMITS.includes(value as (typeof LOCAL_HISTORY_LIMITS)[number])) {
    return
  }
  localHistoryLimit.value = value
  try {
    localStorage.setItem(LIMIT_KEY, String(value))
  } catch {
    // 忽略写入失败
  }
  trim()
}

const history = storedRecords(KEY_PREFIX, (value, id): LocalHistoryEntry | undefined => {
  if (value === null || typeof value !== 'object') return undefined
  const raw = value as Partial<LocalHistoryEntry>
  const comicId = Number(raw.comicId)
  if (comicId !== id || id <= 0) return undefined
  return {
    comicId,
    comicTitle: String(raw.comicTitle ?? ''),
    chapter: Number(raw.chapter) || 0,
    chapterTitle: String(raw.chapterTitle ?? ''),
    totalChapters: Number(raw.totalChapters) || 0,
    lastAt: Number(raw.lastAt) || 0,
    firstAt: Number(raw.firstAt) || 0,
  }
})

function trim(): void {
  if (history.records.size <= localHistoryLimit.value) return
  for (const entry of listLocalHistory().slice(localHistoryLimit.value)) {
    history.remove(entry.comicId)
  }
}

export function recordLocalHistory(entry: Omit<LocalHistoryEntry, 'lastAt' | 'firstAt'>): void {
  if (!Number.isFinite(entry.comicId) || entry.comicId <= 0) {
    return
  }
  const previous = history.records.get(entry.comicId)
  const now = Date.now()
  const next: LocalHistoryEntry = {
    ...entry,
    lastAt: now,
    firstAt: previous?.firstAt ?? now,
  }
  history.set(entry.comicId, next)
  trim()
}

export function localHistoryChapterLabel(entry: LocalHistoryEntry): string {
  return entry.chapterTitle !== '' ? entry.chapterTitle : `第 ${entry.chapter + 1} 话`
}

export function formatHistoryTime(ms: number): string {
  const date = new Date(ms)
  return `${date.getMonth() + 1}/${date.getDate()} ${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`
}

export function listLocalHistory(): LocalHistoryEntry[] {
  return Array.from(history.records.values()).sort((a, b) => b.lastAt - a.lastAt)
}

export function removeLocalHistory(comicId: number): void {
  history.remove(comicId)
}

export function clearLocalHistory(): void {
  for (const id of history.records.keys()) history.remove(id)
}
