import { commands, type CategoryNode, type CategoryResp, type TagBlock } from '../../bindings.ts'
import { useStore } from '../../store.ts'

/// 官方标签/分类本地缓存：进页面先用缓存渲染（0 延迟），后台再刷新
const TAGS_CACHE_KEY = 'search:tagsCache'
const CATEGORIES_CACHE_KEY = 'search:categoriesCache'
/// 超过 24 小时算陈旧：仍然先显示缓存，只是会顺带后台刷新（不清空）
const OFFICIAL_CACHE_TTL_MS = 24 * 60 * 60 * 1000
/// 缓存只存渲染需要的字段，并设上限：标签分组/每组标签/单个标签名，超预算再从后往前丢
const MAX_CACHED_TAG_BLOCKS = 40
const MAX_CACHED_TAGS_PER_BLOCK = 200
const MAX_CACHED_TAG_NAME_LENGTH = 60
const MAX_CACHED_TAG_TITLE_LENGTH = 40
const MAX_CACHED_CATEGORIES = 200
const TAGS_CACHE_CHARS_BUDGET = 192 * 1024

/// localStorage 里的一条缓存：savedAt 用来判断是否超过 24 小时
interface OfficialCacheEntry<T> {
  savedAt: number
  data: T
}

/// 读缓存：JSON 坏了、结构不对、字段缺失都当作没有缓存（返回 undefined），不影响页面
function readOfficialCache<T>(
  key: string,
  normalize: (raw: unknown) => T | undefined,
): OfficialCacheEntry<T> | undefined {
  try {
    const raw = localStorage.getItem(key)
    if (raw === null || raw === '') {
      return undefined
    }
    const parsed: unknown = JSON.parse(raw)
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      return undefined
    }
    const data = normalize((parsed as { data?: unknown }).data)
    if (data === undefined) {
      return undefined
    }
    const savedAtRaw = (parsed as { savedAt?: unknown }).savedAt
    const savedAt =
      typeof savedAtRaw === 'number' && Number.isFinite(savedAtRaw) ? savedAtRaw : 0
    return { savedAt, data }
  } catch {
    return undefined
  }
}

/// 标签缓存只认「分组标题 + 标签名」：坏字段跳过，去重并按上限截断
function normalizeCachedTagBlocks(raw: unknown): TagBlock[] | undefined {
  if (!Array.isArray(raw)) {
    return undefined
  }
  const blocks: TagBlock[] = []
  for (const item of raw) {
    if (blocks.length >= MAX_CACHED_TAG_BLOCKS) {
      break
    }
    if (item === null || typeof item !== 'object') {
      continue
    }
    const content = (item as { content?: unknown }).content
    if (!Array.isArray(content)) {
      continue
    }
    const names: string[] = []
    for (const value of content) {
      if (typeof value !== 'string') {
        continue
      }
      const name = value.trim()
      const truncated =
        name.length > MAX_CACHED_TAG_NAME_LENGTH ? name.slice(0, MAX_CACHED_TAG_NAME_LENGTH) : name
      if (truncated === '' || names.includes(truncated)) {
        continue
      }
      names.push(truncated)
      if (names.length >= MAX_CACHED_TAGS_PER_BLOCK) {
        break
      }
    }
    if (names.length === 0) {
      continue
    }
    const titleRaw = (item as { title?: unknown }).title
    const title =
      typeof titleRaw === 'string' ? titleRaw.trim().slice(0, MAX_CACHED_TAG_TITLE_LENGTH) : ''
    blocks.push({ title, content: names })
  }
  return blocks.length > 0 ? blocks : undefined
}

/// 分类缓存只留按钮需要的 id/name/slug：子分类树和作品数体积大且搜索页不用
function normalizeCachedCategories(raw: unknown): CategoryNode[] | undefined {
  if (!Array.isArray(raw)) {
    return undefined
  }
  const categories: CategoryNode[] = []
  for (const item of raw) {
    if (categories.length >= MAX_CACHED_CATEGORIES) {
      break
    }
    if (item === null || typeof item !== 'object') {
      continue
    }
    const node = item as { id?: unknown; name?: unknown; slug?: unknown }
    if (typeof node.id !== 'number' || !Number.isFinite(node.id)) {
      continue
    }
    if (typeof node.name !== 'string' || typeof node.slug !== 'string') {
      continue
    }
    categories.push({
      id: node.id,
      name: node.name,
      slug: node.slug,
      totalAlbums: 0,
      subCategories: [],
    })
  }
  return categories.length > 0 ? categories : undefined
}

/// 按字符预算裁剪标签缓存：超了从后往前丢分组，保证 localStorage 写得进去
function fitCachedTagBlocks(blocks: TagBlock[]): TagBlock[] {
  const fitted: TagBlock[] = []
  let chars = 0
  for (const block of blocks) {
    const entry: TagBlock = {
      title: block.title,
      content: block.content.slice(0, MAX_CACHED_TAGS_PER_BLOCK),
    }
    const size = JSON.stringify(entry).length + 1
    if (chars + size > TAGS_CACHE_CHARS_BUDGET) {
      break
    }
    fitted.push(entry)
    chars += size
  }
  return fitted
}

function writeOfficialCache<T>(key: string, savedAt: number, data: T): void {
  try {
    localStorage.setItem(key, JSON.stringify({ savedAt, data }))
  } catch {
    // 配额满 / 隐私模式：旧缓存不动，界面继续用内存里的最新数据
  }
}

export function useOfficialCategories() {
  const store = useStore()
  /// 同步读缓存并在首次渲染前塞进 store：标签第一次画出来就有内容，不用等接口
  const cachedTags = readOfficialCache(TAGS_CACHE_KEY, normalizeCachedTagBlocks)
  const cachedCategories = readOfficialCache(CATEGORIES_CACHE_KEY, normalizeCachedCategories)
  /// 两个缓存里更早的时间戳决定整份官方数据是否陈旧（缺失也按陈旧处理）
  let officialCacheSavedAt: number | undefined
  if (cachedTags !== undefined) {
    officialCacheSavedAt = cachedTags.savedAt
  }
  if (cachedCategories !== undefined) {
    officialCacheSavedAt =
      officialCacheSavedAt === undefined
        ? cachedCategories.savedAt
        : Math.min(officialCacheSavedAt, cachedCategories.savedAt)
  }
  if (
    store.categoryResp === undefined &&
    (cachedTags !== undefined || cachedCategories !== undefined)
  ) {
    store.categoryResp = {
      categories: cachedCategories?.data ?? [],
      blocks: cachedTags?.data ?? [],
    }
  }

  /// 缓存缺失或超过 24 小时：仍然先显示旧缓存，只是会在后台刷一次
  function isOfficialCacheStale(): boolean {
    return (
      officialCacheSavedAt === undefined ||
      Date.now() - officialCacheSavedAt > OFFICIAL_CACHE_TTL_MS
    )
  }

  /// 请求成功才写缓存
  function cacheOfficialTags(resp: CategoryResp): void {
    const tags = fitCachedTagBlocks(normalizeCachedTagBlocks(resp.blocks) ?? [])
    const categories = normalizeCachedCategories(resp.categories) ?? []
    const savedAt = Date.now()
    if (tags.length > 0) {
      writeOfficialCache(TAGS_CACHE_KEY, savedAt, tags)
    }
    if (categories.length > 0) {
      writeOfficialCache(CATEGORIES_CACHE_KEY, savedAt, categories)
    }
    if (tags.length > 0 || categories.length > 0) {
      officialCacheSavedAt = savedAt
    }
  }

  /// force = 下拉刷新，跳过缓存判断与在途请求合并，始终请求最新
  let officialRequest: Promise<void> | undefined
  let officialRequestSeq = 0

  async function loadOfficialTags(force = false): Promise<void> {
    if (!force && officialRequest !== undefined) {
      await officialRequest
      return
    }
    const seq = ++officialRequestSeq
    const task = (async () => {
      try {
        const result = await commands.getCategories()
        // 期间又发起了更新的一次请求：旧结果丢掉
        if (seq !== officialRequestSeq) {
          return
        }
        if (result.status === 'error') {
          console.error(result.error)
          return
        }
        store.categoryResp = result.data
        cacheOfficialTags(result.data)
      } catch (error) {
        // 断网/后端失败：保留缓存，不给用户弹错
        console.error(error)
      }
    })()
    if (force) {
      await task
      return
    }
    officialRequest = task
    try {
      await task
    } finally {
      if (officialRequest === task) {
        officialRequest = undefined
      }
    }
  }

  return { isOfficialCacheStale, loadOfficialTags }
}
