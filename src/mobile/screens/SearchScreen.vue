<script setup lang="ts">
import { useFavoriteTags } from '../../search/useFavoriteTags.ts'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { PhMagnifyingGlass, PhTag } from '@phosphor-icons/vue'
import { commands } from '../../bindings.ts'
import type {
  CategoryNode,
  CategoryResp,
  Comic,
  ComicInSearch,
  CommandError,
  LocalTag,
  NovelMeta,
  SearchResult,
  SearchSort,
  TagBlock,
} from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { useMessage } from 'naive-ui'
import { coverThumbUrl } from '../../reader/protocol.ts'
import ComicGrid from '../components/ComicGrid.vue'
import ComicGridCard from '../components/ComicGridCard.vue'
import ListStatus from '../components/ListStatus.vue'
import MobilePager from '../components/MobilePager.vue'
import PullRefreshBar from '../components/PullRefreshBar.vue'
import SearchFilters from '../components/search/SearchFilters.vue'
import SearchHistory from '../components/search/SearchHistory.vue'
import SearchTagGroups from '../components/search/SearchTagGroups.vue'
import MobileSheet from '../components/MobileSheet.vue'
import { clearListCache, readListCache, writeListCache } from '../listCache.ts'
import { useUndoMessage } from '../../useUndoMessage.ts'
import { listLocalHistory } from '../../reader/history.ts'
import { usePageLayer } from '../useNavStack.ts'
import { clearListMemory, readListMemory, useListMemory } from '../listMemory.ts'
import { retryResult } from '../netRetry.ts'
import { LIST_PAGE_SIZE, SEARCH_PAGE_SIZE, pageCountOf, slicePage } from '../paging.ts'
import { usePullRefresh } from '../usePullRefresh.ts'
import {
  beginSearchSession,
  clearSearchResetHandler,
  endSearchSession,
  setSearchResetHandler,
} from '../searchMode.ts'
import { useScreenScroll } from '../useScrollHost.ts'
import { WEEKLY_DAYS, WEEKLY_TYPES, todayWeekday } from '../../weeklySerial.ts'
import type { DetailTarget, MobileScreen, NovelTarget } from '../useNavStack.ts'
import { visibleItems } from '../layoutPreferences.ts'
import { ENGLISH_MANGA_TAG, TAG_BEFORE_ENGLISH, useSearchCategories, useTopCategories } from '../searchCategories.ts'
import type { SearchCategory } from '../searchCategories.ts'

/// 默认列表就是桌面分类树里的「最新A漫」：全部漫画按最近更新排序（c=0）
const LATEST_CATEGORY_SLUG = '0'
const MEMORY_KEY = 'search'
/// 禁漫去碼是官方标签（本地标签缓存里能看到「禁漫去碼/禁漫去码」），不是分类、也不在排序枚举里：
/// 分类接口只吃 c+o，search 的排序只有 Latest/View/Picture/Like，所以按标签关键词搜，与分类互斥
const UNRATED_TAG = '禁漫去碼'
/// 小说列表接口的排序（mr = 最近更新）与默认排行榜（周榜，与排行榜页一致）
const NOVEL_ORDER = 'mr'
const DEFAULT_RANKING_ORDER = 'mv_w'
/// 搜索历史与桌面同一个 key：点击复用、可清空
const HISTORY_KEY = 'search:history'
const MAX_HISTORY = 20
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
/// 首屏前 6 张不吃懒加载（两行），其余一律 lazy
const EAGER_COVERS = 6

/// idle = 空闲态（不预取任何列表）；其余都是结果态，结果区排在标签区下方
type ListMode = 'idle' | 'latest' | 'category' | 'search' | 'novel' | 'ranking' | 'weekly'

interface SearchCache {
  context: string
  page: number
  results: ComicInSearch[]
  total: number
}

/// 稳定排序：去码/汉化组挪到 English Manga 前，其余标签相对顺序不变
function sortTags(tags: string[]): string[] {
  return [...tags].sort((a, b) => {
    if (TAG_BEFORE_ENGLISH.includes(a) && b === ENGLISH_MANGA_TAG) {
      return -1
    }
    if (TAG_BEFORE_ENGLISH.includes(b) && a === ENGLISH_MANGA_TAG) {
      return 1
    }
    return 0
  })
}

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

const { t } = useI18n()
const store = useStore()
const message = useMessage()
const showUndo = useUndoMessage()
const { host, scrollToTop } = useScreenScroll()
const { save, restore } = useListMemory(MEMORY_KEY)
const props = defineProps<{ initialKeyword?: string }>()
const emit = defineEmits<{ navigate: [screen: MobileScreen, detail?: DetailTarget | NovelTarget] }>()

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

const keyword = ref('')
const mode = ref<ListMode>('idle')
/// 每周连载更新：类型与星期来自 weeklySerial.ts（接口 date 为 1..7，1=周一）
const weeklyType = ref<string>('all')
const weeklyDate = ref(todayWeekday())
const activeQuery = ref('')
const activeCategory = ref<CategoryNode>()
const activeTag = ref<string>()
const results = ref<ComicInSearch[]>([])
const novels = ref<NovelMeta[]>([])
const total = ref(0)
const page = ref(1)
const loading = ref(false)
const failed = ref(false)
const loaded = ref(false)
/// 用户本次手动切换标签区（undefined = 跟随默认）；回到 idle 或重新搜索时重置
const tagManualOpen = ref<boolean>()
/// 标签区由状态推导：未搜索态默认展开，结果态默认收起；手动切换只影响当次，不持久化
const drawerOpen = computed(() => tagManualOpen.value ?? (mode.value === 'idle'))
/// 筛选条件：排序对所有列表生效，年月只对关键词搜索生效（官方分类接口不吃年月）
const sortSelected = ref<SearchSort>('Latest')
const yearSelected = ref(0)
const monthSelected = ref(0)
/// 排行榜自己的子选项：类型（与首页分类同源，'0' = 全部）+ 周期（总/月/周/日）
const rankingCategory = ref(LATEST_CATEGORY_SLUG)
const rankingOrder = ref(DEFAULT_RANKING_ORDER)
const history = ref<string[]>([])
loadHistory()
/// 焦点在搜索框（或历史面板）里时，历史面板展开在搜索框正下方
const historyOpen = ref(false)
usePageLayer(historyOpen, () => {
  historyOpen.value = false
  keywordInput.value?.blur()
})
const searchBox = ref<HTMLElement>()
// 只在结果列表回滚时带回搜索框，输入中保持可见。
const hideSearch = ref(false)
watch(() => host?.value, (el, _, cleanup) => {
  if (!el) return
  let anchor = el.scrollTop
  const update = () => {
    const y = Math.max(0, el.scrollTop)
    if (y <= 54 || y < anchor - 10) hideSearch.value = false
    else if (y > anchor + 10) hideSearch.value = true
    else return
    anchor = y
  }
  el.addEventListener('scroll', update, { passive: true })
  cleanup(() => el.removeEventListener('scroll', update))
}, { immediate: true })

const keywordInput = ref<HTMLInputElement>()
const selectedTags = ref<string[]>([])
const localTags = ref<LocalTag[]>([])
const localTagsLoaded = ref(false)
const homeSections = computed(() => visibleItems('home'))
const recent = computed(() => listLocalHistory().slice(0, 6))
const tagOperatorMode = ref<'include' | 'exclude' | null>(null)
const operatorSheetShowing = ref(false)
const showSection = (id: string) => operatorSheetShowing.value || (drawerOpen.value && homeSections.value.includes(id))
/// 官方用户收藏的搜索标签（/tags_favorite）
const favoriteTags = useFavoriteTags(() => showSection('savedTags'))
watch(() => showSection('localTags'), (shown) => {
  if (shown) void loadLocalTags()
}, { immediate: true })
/// 连点分类/标签/翻页时只认最后一次请求
let requestId = 0
let handledPendingSearch = false

/// 分类请求会缓存到 store，整个会话只拉一次
const categoryResp = computed(() => store.categoryResp)
const topCategories = useTopCategories()
const categoryItems = useSearchCategories(topCategories)
const categoryButtons = computed(() => {
  const byId = new Map(categoryItems.value.map((item) => [item.id, item]))
  return visibleItems('categories', [...byId.keys()]).map((id) => byId.get(id)!)
})
const activeCategoryButton = computed(() => {
  if (mode.value === 'search' && activeQuery.value === UNRATED_TAG) return 'unrated'
  return activeCategory.value ? 'category:' + activeCategory.value.id : mode.value
})

function selectCategoryButton(item: SearchCategory) {
  if (item.category) selectCategory(item.category)
  else if (item.id === 'latest') showLatest()
  else if (item.id === 'novel') selectNovel()
  else if (item.id === 'ranking') selectRanking()
  else if (item.id === 'weekly') selectWeekly()
  else if (item.id === 'unrated') toggleUnrated()
}

/// 标签云按接口分组展示，只把去码/汉化组提到 English Manga 前面，其余保持原顺序
const tagBlocks = computed(() =>
  (categoryResp.value?.blocks ?? []).map((block) => ({ ...block, content: sortTags(block.content) })),
)

const isIdle = computed(() => mode.value === 'idle')
const isNovelMode = computed(() => mode.value === 'novel')
/// 排序/年月只对这三个列表有意义：小说只有最近更新，排行榜用自己的子选项
const sortable = computed(
  () => mode.value === 'latest' || mode.value === 'category' || mode.value === 'search',
)
/// 每周连载更新接口每页固定 40 条，其它列表用搜索页大小
const WEEKLY_PAGE_SIZE = 40
const listPageSize = computed(() => {
  if (isNovelMode.value) {
    return LIST_PAGE_SIZE
  }
  return mode.value === 'weekly' ? WEEKLY_PAGE_SIZE : SEARCH_PAGE_SIZE
})
const pageCount = computed(() =>
  pageCountOf(isNovelMode.value ? novels.value.length : total.value, listPageSize.value),
)
/// 小说接口一次返回整份列表，页码在本地切
const displayNovels = computed(() => slicePage(novels.value, page.value, LIST_PAGE_SIZE))
const operatorSelectedTags = computed(() => {
  const mode = tagOperatorMode.value
  if (mode === null) return []
  const prefix = mode === 'include' ? '+' : '-'
  return keyword.value
    .trim()
    .split(/\s+/)
    .filter((token) => token.startsWith(prefix))
    .map((token) => token.slice(1))
})

const listLength = computed(() => (isNovelMode.value ? novels.value.length : results.value.length))

const rankingOrders = computed(() => [
  { value: 'mv', label: t('ranking.total') },
  { value: 'mv_m', label: t('ranking.month') },
  { value: 'mv_w', label: t('ranking.week') },
  { value: 'mv_t', label: t('ranking.day') },
])

const apiLabel = computed(() => {
  if (mode.value === 'novel') {
    return t('tab.novel')
  }
  if (mode.value === 'weekly') {
    return t('mobile.weeklyUpdate')
  }
  return mode.value === 'ranking' ? t('tab.ranking') : t('tab.search')
})
const listTitle = computed(() => {
  if (activeCategory.value !== undefined) {
    return activeCategory.value.name
  }
  if (mode.value === 'search') {
    return t('mobile.searchResults')
  }
  if (mode.value === 'novel') {
    return t('tab.novel')
  }
  if (mode.value === 'ranking') {
    return t('ranking.tabRanking')
  }
  if (mode.value === 'weekly') {
    return t('mobile.weeklyUpdate')
  }
  return t('mobile.latestComics')
})
const loadingText = computed(() => {
  if (mode.value === 'novel') {
    return t('novel.loading')
  }
  if (mode.value === 'ranking') {
    return t('ranking.loading')
  }
  return mode.value === 'latest' ? t('mobile.loading') : t('search.searching')
})
const emptyText = computed(() => {
  if (mode.value === 'novel') {
    return t('novel.empty')
  }
  if (mode.value === 'ranking') {
    return t('ranking.empty')
  }
  return mode.value === 'latest' ? t('mobile.empty') : t('search.nothingFound')
})
const drawerLabel = computed(() =>
  drawerOpen.value ? t('common.collapse') : t('common.expand'),
)

/// 官方分类/榜单纯排序：与桌面 sortToOrder 同一套映射
function sortToOrder(sort: SearchSort): string {
  switch (sort) {
    case 'View':
      return 'mv'
    case 'Picture':
      return 'mp'
    case 'Like':
      return 'tf'
    default:
      return 'mr'
  }
}

/// 搜索结果里纯数字关键词会直接返回一本漫画，交给详情页
function isComicVariant(data: unknown): data is { Comic: Comic } {
  return data !== null && typeof data === 'object' && 'Comic' in data
}

/// 列表请求失败：已经有内容就保留旧列表 + 轻提示，第一次就没取到才进失败态
function handleLoadFailure(error: CommandError, hadData: boolean) {
  if (hadData) {
    loaded.value = true
    message.warning(t('mobile.refreshFailedApi', { api: apiLabel.value }))
    return
  }
  showError(error)
  failed.value = true
}

async function load(nextPage: number) {
  if (mode.value === 'idle') {
    return
  }
  if (mode.value === 'search' && activeQuery.value.trim() === '') {
    return
  }

  // 临时测量：列表接口耗时 / 卡片进 DOM 耗时（页面时钟，和封面 Resource Timing 同一基准）
  loading.value = true
  failed.value = false
  loaded.value = false
  const currentRequest = ++requestId
  const hadData = listLength.value > 0

  try {
    if (mode.value === 'novel') {
      // 小说接口忽略 page，一次取完整份列表
      const result = await retryResult(() => commands.getNovelList(NOVEL_ORDER, 1))
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      novels.value = result.data.list ?? []
      results.value = []
      total.value = result.data.total
      page.value = 1
      loaded.value = true
      return
    }

    if (mode.value === 'weekly') {
      const result = await retryResult(() =>
        commands.getSerialization(weeklyType.value, weeklyDate.value, nextPage),
      )
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      // 每周更新的对象只用到 id / 名称 / 作者，卡片不区分具体类型
      results.value = result.data.list as unknown as typeof results.value
      total.value = result.data.total
      page.value = nextPage
      loaded.value = true
      return
    }

    let data: SearchResult
    if (mode.value === 'ranking') {
      const result = await retryResult(() =>
        commands.getRanking(rankingCategory.value, rankingOrder.value, nextPage),
      )
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      data = result.data
    } else if (mode.value === 'category' && activeCategory.value !== undefined) {
      const slug = activeCategory.value.slug
      const result = await retryResult(() =>
        commands.getRanking(slug, sortToOrder(sortSelected.value), nextPage),
      )
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      data = result.data
    } else if (mode.value === 'search') {
      const result = await retryResult(() =>
        commands.search(
          activeQuery.value,
          nextPage,
          sortSelected.value,
          yearSelected.value === 0 ? null : yearSelected.value,
          monthSelected.value === 0 ? null : monthSelected.value,
        ),
      )
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      if (isComicVariant(result.data)) {
        // 直接按禁漫号命中：先回到空闲态（清关键词、展开标签），再进详情。
        resetToInitial()
        emit('navigate', 'detail', { comicId: result.data.Comic.id, title: result.data.Comic.name })
        return
      }
      data = result.data.SearchResult
    } else {
      const result = await retryResult(() =>
        commands.getRanking(LATEST_CATEGORY_SLUG, sortToOrder(sortSelected.value), nextPage),
      )
      if (currentRequest !== requestId) return
      if (result.status === 'error') {
        handleLoadFailure(result.error, hadData)
        return
      }
      data = result.data
    }

    novels.value = []
    results.value = data.content
    total.value = data.total
    page.value = nextPage
    loaded.value = true
    void measureCardHeight()
  } catch (error) {
    console.error(error)
    if (currentRequest === requestId) {
      if (hadData) {
        loaded.value = true
        message.warning(t('mobile.refreshFailedApi', { api: apiLabel.value }))
      } else {
        failed.value = true
      }
    }
  } finally {
    if (currentRequest === requestId) {
      loading.value = false
    }
  }
}

function changePage(next: number) {
  // 小说列表已经全在本地，翻页只换页码
  if (isNovelMode.value) {
    page.value = next
    scrollToTop()
    return
  }
  void load(next)
  scrollToTop()
}

/// 位置记忆上下文
function memoryContext(): string {
  return JSON.stringify({
    mode: mode.value,
    query: activeQuery.value,
    categoryId: activeCategory.value?.id ?? null,
    tag: activeTag.value ?? null,
    sort: sortSelected.value,
    year: yearSelected.value,
    month: monthSelected.value,
    rankingCategory: rankingCategory.value,
    rankingOrder: rankingOrder.value,
  })
}

/// 主动刷新 / 下拉刷新：强制跳过缓存判断，重拉官方标签与当前列表的第一页
async function refresh() {
  const officialRefreshed = loadOfficialTags(true)
  if (isIdle.value) {
    // 空闲态也要刷新官方标签：用户下拉就是想看最新的
    await officialRefreshed
    return
  }
  clearListMemory(MEMORY_KEY)
  clearListCache(MEMORY_KEY)
  await Promise.all([load(1), officialRefreshed])
  scrollToTop()
}

const { pullDistance, refreshing } = usePullRefresh(refresh)

function openComic(comic: ComicInSearch) {
  emit('navigate', 'detail', { comicId: comic.id, title: comic.name })
}

function openNovel(novel: NovelMeta) {
  emit('navigate', 'detail', { novel })
}

/// 分类 / 小说 / 排行榜 / 关键词四个入口互斥：切换时先把另外几块清干净
/// 进入结果态时重置手动状态，标签区回到默认收起
function enterMode(next: ListMode) {
  mode.value = next
  if (next !== 'search') {
    tagOperatorMode.value = null
  }
  beginSearchSession()
  tagManualOpen.value = undefined
  activeCategory.value = undefined
  activeTag.value = undefined
  activeQuery.value = ''
  keyword.value = ''
  selectedTags.value = []
  results.value = []
  novels.value = []
  total.value = 0
  page.value = 1
  historyOpen.value = false
}

function selectWeekly() {
  enterMode('weekly')
  void load(1)
  scrollToTop()
}

function selectWeeklyType(value: string) {
  if (weeklyType.value === value) {
    return
  }
  weeklyType.value = value
  enterMode('weekly')
  void load(1)
  scrollToTop()
}

function selectWeeklyDay(date: number) {
  if (weeklyDate.value === date) {
    return
  }
  weeklyDate.value = date
  enterMode('weekly')
  void load(1)
  scrollToTop()
}

/// 「全部」：默认列表，与分类按钮同一形态（结果态）
function showLatest() {
  enterMode('latest')
  void load(1)
  scrollToTop()
}

function submitSearch() {
  const query = keyword.value.trim()
  // 空框点搜索 = 回空闲态，和清空搜索框同一个结果
  if (query === '') {
    resetToInitial()
    return
  }
  enterMode('search')
  pushHistory(query)
  activeQuery.value = query
  keyword.value = query
  keywordInput.value?.blur()
  void load(1)
  scrollToTop()
}

function selectCategory(category: CategoryNode) {
  enterMode('category')
  activeCategory.value = category
  void load(1)
  scrollToTop()
}

/// 小说按钮：和同人/单本一样当作一次「结果」展示，只是换接口换卡片
function selectNovel() {
  enterMode('novel')
  void load(1)
  scrollToTop()
}

/// 排行榜按钮：默认第一页，子选项（总榜/月榜/周榜/日榜）显示在分类按钮下方
function selectRanking() {
  enterMode('ranking')
  void load(1)
  scrollToTop()
}

/// 切类型 / 切周期都按两者的组合重拉第一页
function selectRankingCategory(slug: string) {
  if (rankingCategory.value === slug) {
    return
  }
  rankingCategory.value = slug
  void load(1)
  scrollToTop()
}

function selectRankingOrder(value: string) {
  if (rankingOrder.value === value) {
    return
  }
  rankingOrder.value = value
  void load(1)
  scrollToTop()
}

function selectTag(tag: string) {
  enterMode('search')
  activeTag.value = tag
  activeQuery.value = tag
  keyword.value = tag
  pushHistory(tag)
  selectedTags.value = [tag]
  void load(1)
  scrollToTop()
}

/// 输入时取消标签选中
function onKeywordInput(event?: Event) {
  // 同步输入值
  const target = event?.target
  if (target instanceof HTMLInputElement && keyword.value !== target.value) {
    keyword.value = target.value
  }
  if (typeof keyword.value !== 'string') {
    keyword.value = ''
  }
  activeTag.value = undefined
  selectedTags.value = []
}

/// 清空搜索框
function clearKeyword() {
  keyword.value = ''
  onKeywordInput()
  keywordInput.value?.focus()
}

/// 焦点进入搜索框（或历史面板）时展开历史；离开时收起
function openHistory() {
  loadHistory()
  historyOpen.value = true
}

function onSearchFocusOut(event: FocusEvent) {
  const next = event.relatedTarget
  if (next instanceof Node && searchBox.value?.contains(next) === true) {
    return
  }
  historyOpen.value = false
}

/// 用户手动点标题才收起/展开；展开时才去读本地标签。换页/刷新不改变当前状态
function toggleTagDrawer() {
  tagManualOpen.value = !drawerOpen.value
  if (drawerOpen.value) {
    // 缓存陈旧时后台刷新
    if (isOfficialCacheStale()) {
      void loadOfficialTags()
    }
  }
}

// ---------- 筛选：排序 / 时间 ----------

/// 排序 / 年月变了就重拉第一页；分类浏览只吃排序，年月只在关键词搜索里生效
function applyFilters() {
  void load(1)
  scrollToTop()
}

// 已执行的条件以 activeQuery 为准，不把正在编辑的草稿误当成当前结果。
const appliedOperators = computed(() =>
  [...new Set(activeQuery.value.split(/\s+/).filter(token => /^[+-].+/.test(token)))],
)
function removeCondition(value: string | null) {
  const remove = (text: string) => text.split(/\s+/)
    .filter(token => value === null ? !appliedOperators.value.includes(token) : token !== value)
    .join(' ').trim()
  if (value === null) {
    yearSelected.value = 0
    monthSelected.value = 0
  }
  keyword.value = remove(keyword.value)
  activeQuery.value = remove(activeQuery.value)
  if (!activeQuery.value) {
    const draft = keyword.value
    resetToInitial()
    keyword.value = draft
    return
  }
  applyFilters()
}

function selectSort(value: SearchSort) {
  if (sortSelected.value === value) {
    return
  }
  sortSelected.value = value
  applyFilters()
}

function selectYear(value: number) {
  if (yearSelected.value === value) {
    return
  }
  yearSelected.value = value
  applyFilters()
}

function selectMonth(value: number) {
  if (monthSelected.value === value) {
    return
  }
  monthSelected.value = value
  applyFilters()
}

function resetTimeFilter() {
  if (yearSelected.value === 0 && monthSelected.value === 0) {
    return
  }
  yearSelected.value = 0
  monthSelected.value = 0
  applyFilters()
}

/// 禁漫去碼：官方标签，和分类互斥（标签是全局的，点它时分类让位），再点一次回默认列表
function toggleUnrated() {
  if (mode.value === 'search' && activeQuery.value === UNRATED_TAG) {
    showLatest()
    return
  }
  keyword.value = UNRATED_TAG
  selectTag(UNRATED_TAG)
}

// ---------- 标签筛选 ----------

/// 标签是单选：点一下立即按它搜，替换当前条件
function onTagClick(tag: string) {
  tagOperatorMode.value = null
  selectTag(tag)
}

function toggleTagOperator(mode: 'include' | 'exclude') {
  if (tagOperatorMode.value === mode && operatorSheetShowing.value) {
    operatorSheetShowing.value = false
    return
  }
  tagOperatorMode.value = mode
  operatorSheetShowing.value = true
}

function onOperatorSheetShowing(value: boolean) {
  operatorSheetShowing.value = value
  if (!value) {
    tagOperatorMode.value = null
  }
}

/// 包含/排除：操作搜索关键词，而不是本地隐藏结果
function applyOperatorTag(tag: string) {
  const mode = tagOperatorMode.value
  if (mode === null) return
  const token = (mode === 'include' ? '+' : '-') + tag
  let tokens = keyword.value.trim().split(/\s+/).filter(Boolean)
  if (tokens.includes(token)) {
    tokens = tokens.filter((item) => item !== token)
  } else {
    tokens = tokens.filter((item) => item !== `+${tag}` && item !== `-${tag}`)
    tokens.push(token)
  }
  keyword.value = tokens.join(' ')
  if (keyword.value.trim() === '') {
    resetToInitial()
    return
  }
  submitSearch()
}

/// 本地标签（下载目录 + 导出目录）第一次展开标签区时才读，别拖慢搜索页首屏
async function loadLocalTags() {
  if (localTagsLoaded.value) {
    return
  }
  localTagsLoaded.value = true
  try {
    localTags.value = await commands.getLocalTagsAll()
  } catch (error) {
    localTagsLoaded.value = false
    console.error(error)
  }
}

const displayTotal = computed(() => (isNovelMode.value ? novels.value.length : total.value))

/// 外壳全部渲染（总高度一次确定，分页器不漂移）；卡片高度测一次写进 CSS 变量，
/// 屏幕外的卡用 content-visibility 跳过布局/绘制，图片仍按可见性挂载
const comicsGrid = ref<InstanceType<typeof ComicGrid>>()
const cardHeightPx = ref(0)

async function measureCardHeight() {
  await nextTick()
  const grid: HTMLElement | undefined = comicsGrid.value?.$el
  const card = grid?.querySelector<HTMLElement>('.comic-card')
  const height = card?.offsetHeight ?? 0
  if (height > 0) {
    cardHeightPx.value = height
  }
}
const statusVisible = computed(
  () => loading.value || failed.value || (loaded.value && listLength.value === 0),
)
const statusLoading = computed(() => loading.value)
const statusEmpty = computed(
  () => !statusLoading.value && !failed.value && loaded.value && listLength.value === 0,
)

// ---------- 搜索历史 ----------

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

/// 点历史 = 填回搜索框再搜一次
function useHistory(value: string) {
  keyword.value = value
  submitSearch()
}

/// 返回键 / 空搜索：清空关键词与筛选，回到极简空闲态（不预取列表）
function resetToInitial() {
  keyword.value = ''
  activeQuery.value = ''
  activeCategory.value = undefined
  activeTag.value = undefined
  selectedTags.value = []
  historyOpen.value = false
  sortSelected.value = 'Latest'
  yearSelected.value = 0
  monthSelected.value = 0
  results.value = []
  novels.value = []
  total.value = 0
  page.value = 1
  loaded.value = false
  failed.value = false
  loading.value = false
  mode.value = 'idle'
  tagOperatorMode.value = null
  endSearchSession()
  // 回到未搜索态：清掉手动状态，标签区自动展开
  tagManualOpen.value = undefined
  // 作废在途请求：回到空闲态后它们不该再把结果写回来
  requestId += 1
  keywordInput.value?.blur()
  clearListMemory(MEMORY_KEY)
  clearListCache(MEMORY_KEY)
  scrollToTop()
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

/// 返回这一屏时恢复的列表状态：只有上下文一致才恢复页码和滚动位置
const saved = readListMemory(MEMORY_KEY)
const savedState = (() => {
  if (saved === undefined) {
    return undefined
  }
  try {
    return JSON.parse(saved.context) as {
      mode?: ListMode
      query?: string
      categoryId?: number | null
      tag?: string | null
      sort?: SearchSort
      year?: number
      month?: number
      rankingCategory?: string
      rankingOrder?: string
    }
  } catch (error) {
    console.error(error)
    return undefined
  }
})()

/// 把记忆里的筛选条件放回输入框 / 分类 / 榜单；分类已经被删掉或记忆是空闲态就回空闲态
function applySavedState(state: NonNullable<typeof savedState>): boolean {
  if (
    state.sort === 'Latest' ||
    state.sort === 'View' ||
    state.sort === 'Picture' ||
    state.sort === 'Like'
  ) {
    sortSelected.value = state.sort
  }
  yearSelected.value = typeof state.year === 'number' ? state.year : 0
  monthSelected.value = typeof state.month === 'number' ? state.month : 0
  if (typeof state.rankingCategory === 'string') {
    rankingCategory.value = state.rankingCategory
  }
  if (typeof state.rankingOrder === 'string') {
    rankingOrder.value = state.rankingOrder
  }

  if (state.mode === 'search' && typeof state.query === 'string' && state.query !== '') {
    mode.value = 'search'
    activeQuery.value = state.query
    keyword.value = state.query
    activeTag.value = state.tag ?? undefined
    // 回来时标签高亮跟搜索条件一起恢复
    selectedTags.value = state.tag === null || state.tag === undefined ? [] : [state.tag]
    activeCategory.value = undefined
    return true
  }
  if (state.mode === 'category' && typeof state.categoryId === 'number') {
    const category = (store.categoryResp?.categories ?? []).find(
      (item) => item.id === state.categoryId,
    )
    if (category === undefined) {
      return false
    }
    mode.value = 'category'
    activeCategory.value = category
    activeTag.value = undefined
    activeQuery.value = ''
    keyword.value = ''
    return true
  }
  if (state.mode === 'novel') {
    mode.value = 'novel'
    return true
  }
  if (state.mode === 'ranking') {
    mode.value = 'ranking'
    return true
  }
  if (state.mode === 'latest') {
    mode.value = 'latest'
    return true
  }
  return false
}

function applySearchSeed(pending: string) {
  handledPendingSearch = true
  clearListMemory(MEMORY_KEY)
  enterMode('search')
  activeQuery.value = pending
  keyword.value = pending
  pushHistory(pending)
  void load(1)
  scrollToTop()
}

// 详情页点标签：填进搜索框并直接搜（挂载前就带进来的也算）
watch(
  () => store.pendingSearch,
  (pending) => {
    if (pending === undefined) {
      return
    }
    store.pendingSearch = undefined
    applySearchSeed(pending)
  },
  { immediate: true },
)
watch(
  () => props.initialKeyword,
  (pending) => {
    if (pending !== undefined) applySearchSeed(pending)
  },
  { immediate: true },
)

/// 有缓存且筛选条件一致：直接把列表塞回去（返回时秒开，不重新请求第一页）
async function restoreCache(scrollTop?: number): Promise<boolean> {
  if (isIdle.value) {
    return false
  }
  const cache = readListCache<SearchCache>(MEMORY_KEY)
  if (cache === undefined || cache.results.length === 0 || cache.context !== memoryContext()) {
    return false
  }
  results.value = cache.results
  total.value = cache.total
  page.value = Math.min(cache.page, pageCount.value)
  loaded.value = true
  loading.value = false
  if (scrollTop !== undefined) {
    await restore(scrollTop)
  }
  return true
}

let searchResetToken = 0

onMounted(async () => {
  searchResetToken = setSearchResetHandler(resetToInitial)
  loadHistory()
  void loadOfficialTags()
  if (handledPendingSearch) {
    return
  }
  // 没有列表记忆 = 直接停在空闲态，不预取最新列表
  if (saved === undefined || savedState === undefined) {
    return
  }
  if (savedState.mode === 'category' && (store.categoryResp?.categories.length ?? 0) === 0) {
    // 有缓存分类就直接恢复；完全没有时才等这一次请求
    await loadOfficialTags()
  }
  if (!applySavedState(savedState)) {
    mode.value = 'idle'
    endSearchSession()
    return
  }
  beginSearchSession()
  if (await restoreCache(saved.scrollTop)) {
    return
  }
  await load(saved.page)
  page.value = Math.min(saved.page, pageCount.value)
  await restore(saved.scrollTop)
})

onBeforeUnmount(() => {
  clearSearchResetHandler(searchResetToken)
  if (isIdle.value) {
    return
  }
  save(page.value, memoryContext())
  // 小说列表一次取完，没必要缓存
  if (!isNovelMode.value) {
    writeListCache<SearchCache>(MEMORY_KEY, {
      context: memoryContext(),
      page: page.value,
      results: results.value,
      total: total.value,
    })
  }
})
</script>

<template>
  <section class="screen">
    <pull-refresh-bar :distance="pullDistance" :refreshing="refreshing" />

    <div class="search-sticky" :class="{ tucked: !isIdle && hideSearch && !historyOpen }">
      <div ref="searchBox" class="search-box" @focusin="openHistory" @focusout="onSearchFocusOut">
        <form class="search-form" @submit.prevent="submitSearch">
          <div class="search-input-wrap">
            <input
              ref="keywordInput"
              v-model="keyword"
              class="search-input"
              type="text"
              enterkeyhint="search"
              :placeholder="t('search.keywordLabel')"
              @input="onKeywordInput" />
            <button
              v-if="keyword !== ''"
              class="search-clear"
              type="button"
              :aria-label="t('common.cancel')"
              @click="clearKeyword">
              ×
            </button>
          </div>
          <button class="search-button" type="submit" :disabled="loading">
            <ph-magnifying-glass :size="18" />
            {{ t('tab.search') }}
          </button>
        </form>

        <!-- 搜索历史：焦点态展开在搜索框正下方，点一条就填回去搜 -->
        <search-history
          v-if="historyOpen && history.length > 0"
          class="history"
          :items="history"
          @select="useHistory"
          @remove="removeHistory"
          @clear="removeHistory()" />
      </div>

    </div>

    <div v-if="categoryButtons.length || sortable || mode === 'ranking' || mode === 'weekly'" class="head">
      <div v-if="categoryButtons.length" class="category-bar">
        <button
          v-for="item in categoryButtons"
          :key="item.id"
          class="category-chip"
          :class="{ active: item.id === activeCategoryButton }"
          :aria-pressed="item.id === activeCategoryButton"
          :title="item.id === 'unrated' ? t('mobile.unratedHint') : undefined"
          type="button"
          @click="selectCategoryButton(item)">
          {{ item.label }}
        </button>
      </div>

      <!-- 排行榜：第一排类型（与首页分类同源，'0' = 全部），第二排周期；两排都单选，组合起来请求 -->
      <template v-if="mode === 'ranking'">
        <div class="category-bar sub">
          <button
            class="category-chip sm"
            :class="{ active: rankingCategory === LATEST_CATEGORY_SLUG }"
            type="button"
            @click="selectRankingCategory(LATEST_CATEGORY_SLUG)">
            {{ t('ranking.all') }}
          </button>
          <button
            v-for="category in topCategories"
            :key="category.id"
            class="category-chip sm"
            :class="{ active: rankingCategory === category.slug }"
            type="button"
            @click="selectRankingCategory(category.slug)">
            {{ category.name }}
          </button>
        </div>
        <div class="category-bar sub">
          <button
            v-for="item in rankingOrders"
            :key="item.value"
            class="category-chip sm"
            :class="{ active: rankingOrder === item.value }"
            type="button"
            @click="selectRankingOrder(item.value)">
            {{ item.label }}
          </button>
        </div>
      </template>

      <!-- 每周连载更新：类型（全部/日漫/韩漫）+ 星期（周一..周日） -->
      <template v-if="mode === 'weekly'">
        <div class="category-bar sub">
          <button
            v-for="item in WEEKLY_TYPES"
            :key="item.value"
            class="category-chip sm"
            :class="{ active: weeklyType === item.value }"
            type="button"
            @click="selectWeeklyType(item.value)">
            {{ t(item.labelKey) }}
          </button>
        </div>
        <div class="category-bar sub">
          <button
            v-for="day in WEEKLY_DAYS"
            :key="day.date"
            class="category-chip sm"
            :class="{ active: weeklyDate === day.date }"
            type="button"
            @click="selectWeeklyDay(day.date)">
            {{ t(day.labelKey) }}
          </button>
        </div>
      </template>

      <!-- 筛选条：只在接受排序的列表里出现（小说只有最近更新，排行榜用自己的子选项） -->
      <search-filters
        v-if="sortable"
        :sort="sortSelected"
        :year="yearSelected"
        :month="monthSelected"
        :time-enabled="mode === 'search'"
        :include-active="tagOperatorMode === 'include' || appliedOperators.some(token => token.startsWith('+'))"
        :exclude-active="tagOperatorMode === 'exclude' || appliedOperators.some(token => token.startsWith('-'))"
        :search-mode="mode === 'search'"
        @select-sort="selectSort"
        @select-year="selectYear"
        @select-month="selectMonth"
        @reset-time="resetTimeFilter"
        @toggle-include="toggleTagOperator('include')"
        @toggle-exclude="toggleTagOperator('exclude')" />

      <div v-if="mode === 'search' && (yearSelected || monthSelected || appliedOperators.length)" class="applied">
        <button v-if="yearSelected" type="button" @click="selectYear(0)">{{ t('search.year', { year: yearSelected }) }} ×</button>
        <button v-if="monthSelected" type="button" @click="selectMonth(0)">{{ t('search.month', { month: monthSelected }) }} ×</button>
        <button v-for="token in appliedOperators" :key="token" type="button" @click="removeCondition(token)">
          {{ token }} ×
        </button>
        <button type="button" @click="removeCondition(null)">{{ t('search.resetFilters') }}</button>
      </div>
    </div>

    <!-- 标签区默认展开，只有用户手动点标题才收起（选择记在 localStorage） -->
    <div v-if="homeSections.length" class="tag-drawer">
      <button
        class="drawer-toggle"
        type="button"
        :aria-expanded="drawerOpen"
        @click="toggleTagDrawer">
        <ph-tag :size="14" />
        <span>
          {{
            selectedTags.length > 0
              ? t('mobile.tagsSelected', { count: selectedTags.length })
              : t('mobile.tagsEntry')
          }}
        </span>
        <span class="drawer-action">{{ drawerLabel }}</span>
      </button>
      <search-tag-groups
        v-if="drawerOpen"
        :sections="homeSections"
        :blocks="tagBlocks"
        :favorite-tags="favoriteTags"
        :local-tags="localTags"
        :selected="selectedTags"
        :empty-text="t('mobile.tagsUnavailable')"
        :clear-text="t('search.resetFilters')"
        @select="onTagClick"
        @clear="selectedTags = []">
        <template #history>
          <div v-if="history.length" class="tag-group">
            <span class="tag-group-title">{{ t('search.history') }}</span>
            <div class="tag-list">
              <button v-for="item in history" :key="item" type="button" class="tag" @click="useHistory(item)">
                {{ item }}
              </button>
            </div>
          </div>
        </template>
        <template #recent>
          <div v-if="recent.length" class="tag-group">
            <span class="tag-group-title">{{ t('layout.recent') }}</span>
            <div class="tag-list">
              <button
                v-for="item in recent"
                :key="item.comicId"
                type="button"
                class="tag"
                @click="emit('navigate', 'detail', { comicId: item.comicId, title: item.comicTitle })">
                {{ item.comicTitle || 'JM' + item.comicId }}
              </button>
            </div>
          </div>
        </template>
      </search-tag-groups>
    </div>

    <!-- 列表区只在结果态出现；空闲态停在搜索框 + 标签区 -->
    <template v-if="!isIdle">
      <div class="list-head">
        <span class="list-title">{{ listTitle }}</span>
        <span v-if="displayTotal > 0" class="list-count">
          {{ t('search.resultTotalShort', { count: displayTotal }) }}
        </span>
      </div>

      <list-status
        v-if="statusVisible"
        :loading="statusLoading"
        :failed="failed"
        :empty="statusEmpty"
        :loading-text="loadingText"
        :failed-text="t('mobile.loadFailedApi', { api: apiLabel })"
        :empty-text="emptyText"
        @retry="load(page)" />

      <template v-else>
        <!-- 小说用同一张 3 列卡片，只是数据和详情目标换一套 -->
        <comic-grid v-if="isNovelMode">
          <comic-grid-card
            v-for="(novel, index) in displayNovels"
            :key="novel.id"
            :image="novel.image ?? ''"
            :title="novel.name ?? ''"
            :eager="index < EAGER_COVERS"
            @select="openNovel(novel)" />
        </comic-grid>
        <comic-grid
          v-else
          ref="comicsGrid"
          :style="cardHeightPx > 0 ? { '--card-h': `${cardHeightPx}px` } : undefined">
          <comic-grid-card
            v-for="(comic, index) in results"
            :comic-id="comic.id"
            :favorite="comic.isFavorite"
            :key="comic.id"
            :image="coverThumbUrl(comic.id)"
            :title="comic.name"
            :author="comic.author"
            :eager="index < EAGER_COVERS"
            @select="openComic(comic)" />
        </comic-grid>
        <mobile-pager
          v-if="listLength > 0"
          :page="page"
          :page-count="pageCount"
          @update:page="changePage" />
      </template>
    </template>


    <mobile-sheet
      :showing="operatorSheetShowing"
      :title="tagOperatorMode === 'include' ? t('search.includeTags') : t('search.excludeTags')"
      @update:showing="onOperatorSheetShowing">
      <search-tag-groups
        :blocks="tagBlocks"
        :favorite-tags="favoriteTags"
        :local-tags="localTags"
        :selected="operatorSelectedTags"
        :empty-text="t('mobile.tagsUnavailable')"
        @select="applyOperatorTag" />
    </mobile-sheet>
  </section>
</template>

<style scoped>

.screen {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 10px 8px;
}

.head {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.search-sticky {
  position: sticky;
  top: 0;
  z-index: 5;
  margin: 0 -8px;
  padding: 6px 8px;
  background: #f5f5f6;
  transition: transform 150ms ease;
}

.search-sticky.tucked {
  transform: translateY(-105%);
  pointer-events: none;
}

@media (prefers-reduced-motion: reduce) {
  .search-sticky { transition: none; }
}

.applied {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  scrollbar-width: none;
}

.applied button {
  flex: none;
  padding: 6px 10px;
  border: none;
  border-radius: 999px;
  background: #fff2e6;
  color: #ac5000;
  font-size: 12px;
}

.applied button:last-child {
  background: transparent;
}

.search-box {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.search-form {
  display: flex;
  gap: 8px;
}

.search-input-wrap {
  position: relative;
  display: flex;
  flex: 1;
  min-width: 0;
}

.search-input {
  flex: 1;
  min-width: 0;
  height: 40px;
  padding: 0 12px;
  border: 1px solid #e6e6e6;
  border-radius: 10px;
  background: #fff;
  color: inherit;
  font-size: 14px;
  outline: none;
}

.search-input:focus {
  border-color: #ffb152;
}

.search-input-wrap .search-input {
  width: 100%;
  padding-right: 34px;
}

.search-clear {
  position: absolute;
  top: 50%;
  right: 8px;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: #666;
  font-size: 16px;
  line-height: 1;
  transform: translateY(-50%);
}

.search-button {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  gap: 4px;
  padding: 0 14px;
  border: none;
  border-radius: 10px;
  background: #ff7a00;
  color: #fff;
  font-size: 14px;
}

.search-button:disabled {
  opacity: 0.6;
}

.category-bar {
  display: flex;
  gap: 6px;
  overflow-x: auto;
  padding-bottom: 2px;
  scrollbar-width: none;
}

.category-bar::-webkit-scrollbar {
  display: none;
}

.category-chip {
  flex: 0 0 auto;
  padding: 6px 14px;
  border: 1px solid #ffd6b0;
  border-radius: 999px;
  background: #fff;
  color: #d96200;
  font-size: 13px;
}

.category-chip.active {
  border-color: #ff7a00;
  background: #ff7a00;
  color: #fff;
  font-weight: 600;
}

/* 排行榜的周/月/总/日：比分类小一号，表示它属于当前分类的子选项 */
.category-chip.sm {
  padding: 4px 12px;
  font-size: 12px;
}

.category-bar.sub .category-chip {
  border-color: #e6e6e6;
  color: #666;
}

.category-bar.sub .category-chip.active {
  border-color: #ff7a00;
  background: #fff2e6;
  color: #d96200;
}



.tag-drawer {
  border-radius: 12px;
  background: #fff;
}

.drawer-toggle {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 10px 12px;
  border: none;
  border-radius: 12px;
  background: none;
  color: #555;
  font-size: 13px;
  text-align: left;
}

.drawer-toggle:active {
  background: #fafafa;
}

.drawer-action {
  margin-left: auto;
  color: #999;
  font-size: 12px;
}

.tag-groups {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 0 12px 12px;
}

.tag-group {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.tag-group-title {
  color: #999;
  font-size: 11px;
}

.tag-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.tag {
  max-width: 100%;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 4px 10px;
  border: 1px solid #eee;
  border-radius: 999px;
  background: #fafafa;
  color: #555;
  font-size: 12px;
}

/* 单选态 = 当前搜索条件 */
.tag.current {
  border-color: #ff7a00;
  background: #ff7a00;
  color: #fff;
  font-weight: 600;
}

.tag-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  padding-top: 2px;
}

.tag-clear {
  padding: 5px 11px;
  border: none;
  background: none;
  color: #999;
  font-size: 12px;
}

.tag-empty {
  margin: 0;
  color: #999;
  font-size: 12px;
}

.list-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  padding: 0 2px;
}

.list-title {
  font-size: 14px;
  font-weight: 600;
}

.list-count {
  color: #888;
  font-size: 12px;
}
</style>
