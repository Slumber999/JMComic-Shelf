import { storedRecords } from './storedRecords.ts'
import { t } from '../i18n.ts'

/// 阅读进度：存在 localStorage 的 `reader:<comicId>` 里
/// - 只记多章漫画，而且只精确到章节：单章短篇每次都从头读，不记进度
export interface ReaderProgress {
  /// 章节下标（从 0 开始）
  chapter: number
  /// 当前章节名
  chapterTitle: string
  /// 漫画名
  comicTitle: string
  /// 章节总数
  totalChapters: number
  /// 最后阅读时间（毫秒时间戳）
  updatedAt: number
}

function normalize(raw: unknown): ReaderProgress | undefined {
  if (raw === null || typeof raw !== 'object') {
    return undefined
  }
  const data = raw as Record<string, unknown>
  return {
    chapter: Number(data.chapter) || 0,
    chapterTitle: String(data.chapterTitle ?? ''),
    comicTitle: String(data.comicTitle ?? ''),
    totalChapters: Number(data.totalChapters) || 0,
    updatedAt: Number(data.updatedAt) || 0,
  }
}

// 旧版本还记单章进度，读取时忽略。
const progressMap = storedRecords('reader:', (raw) => {
  const progress = normalize(raw)
  return progress && progress.totalChapters > 1 ? progress : undefined
})

export function getProgress(comicId: number): ReaderProgress | undefined {
  return progressMap.records.get(comicId)
}

/// 上次读的漫画（用于「继续阅读」）
export function lastProgress(): { comicId: number; progress: ReaderProgress } | undefined {
  let best: { comicId: number; progress: ReaderProgress } | undefined
  for (const [comicId, progress] of progressMap.records) {
    if (best === undefined || progress.updatedAt > best.progress.updatedAt) {
      best = { comicId, progress }
    }
  }
  return best
}

/// 记进度；单章漫画不记，顺手把可能残留的旧记录删掉
export function saveProgress(comicId: number, progress: Omit<ReaderProgress, 'updatedAt'>) {
  if (progress.totalChapters <= 1) {
    progressMap.remove(comicId)
    return
  }

  const value: ReaderProgress = { ...progress, updatedAt: Date.now() }
  progressMap.set(comicId, value)
}

/// 「读到第 3 话」
export function progressLabel(progress: ReaderProgress): string {
  return t('progress.readToChapter', { chapter: progress.chapter + 1 })
}

// ---------- 已读章节 ----------

/// 已读章节：单独存 `reader-read:<comicId>`，值形如 `{ "3": { at: 1700000000000 } }`
/// - 不塞进 ReaderProgress：避免清除进度时一起删除已读记录
/// - 每本最多 1000 条，超出按 at 最旧的淘汰
const READ_KEY_PREFIX = 'reader-read:'
const MAX_READ_CHAPTERS = 1000

export interface ReadChapterEntry {
  /// 首次标记为已读的时间（毫秒时间戳），只用于淘汰
  at: number
}

type ReadChapterRecord = Record<number, ReadChapterEntry>

const readChaptersMap = storedRecords(READ_KEY_PREFIX, normalizeReadChapters)

/// 容错解析：坏数据、旧格式（只存了时间戳数字）都尽量还原，认不出来的当空
function normalizeReadChapters(raw: unknown): ReadChapterRecord {
  if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) {
    return {}
  }
  const record: ReadChapterRecord = {}
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    const index = Number(key)
    if (!Number.isInteger(index) || index < 0) {
      continue
    }
    const at = typeof value === 'number' ? value : Number((value as { at?: unknown } | null)?.at)
    record[index] = { at: Number.isFinite(at) && at > 0 ? at : 0 }
  }
  return record
}

/// 超出上限时保留 at 最新的那些
function trimReadChapters(record: ReadChapterRecord): ReadChapterRecord {
  const entries = Object.entries(record) as [string, ReadChapterEntry][]
  if (entries.length <= MAX_READ_CHAPTERS) {
    return record
  }

  const kept: ReadChapterRecord = {}
  for (const [key, entry] of entries.sort((a, b) => b[1].at - a[1].at).slice(0, MAX_READ_CHAPTERS)) {
    kept[Number(key)] = entry
  }
  return kept
}

/// 某本漫画已读的章节下标
export function getReadChapters(comicId: number): Set<number> {
  const record = readChaptersMap.records.get(comicId)
  return new Set(record === undefined ? [] : Object.keys(record).map(Number))
}

export function isChapterRead(comicId: number, chapterIndex: number): boolean {
  return readChaptersMap.records.get(comicId)?.[chapterIndex] !== undefined
}

export function markChapterRead(comicId: number, chapterIndex: number) {
  if (!Number.isInteger(chapterIndex) || chapterIndex < 0) {
    return
  }

  const current = readChaptersMap.records.get(comicId) ?? {}
  if (current[chapterIndex] !== undefined) {
    return
  }

  const next = trimReadChapters({ ...current, [chapterIndex]: { at: Date.now() } })
  readChaptersMap.set(comicId, next)
}

export function clearComicRead(comicId: number) {
  readChaptersMap.remove(comicId)
}
