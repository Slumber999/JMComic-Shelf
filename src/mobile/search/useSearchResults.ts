import { ref } from 'vue'
import { commands, type ComicInSearch, type CommandError, type NovelMeta, type SearchSort } from '../../bindings.ts'
import { retryResult } from '../netRetry.ts'

export const LATEST_CATEGORY_SLUG = '0'
export type ListMode = 'idle' | 'latest' | 'category' | 'search' | 'novel' | 'ranking' | 'weekly'
export type SearchCard = Pick<ComicInSearch, 'id' | 'name' | 'author' | 'isFavorite'>

interface SearchCriteria {
  mode: ListMode
  query: string
  sort: SearchSort
  year: number
  month: number
  category?: string
  rankingCategory: string
  rankingOrder: string
  weeklyType: string
  weeklyDate: number
}

interface SearchOptions {
  criteria: () => SearchCriteria
  onComic: (comic: { id: number; name: string }) => void
  onFailure: (hadData: boolean, error?: CommandError) => void
  onCardsReady: () => void
}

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

export function useSearchResults(options: SearchOptions) {
  const results = ref<SearchCard[]>([])
  const novels = ref<NovelMeta[]>([])
  const total = ref(0)
  const page = ref(1)
  const loading = ref(false)
  const failed = ref(false)
  const loaded = ref(false)
  let requestId = 0

  function invalidate() {
    requestId++
    loading.value = false
  }

  function clearResults() {
    invalidate()
    results.value = []
    novels.value = []
    total.value = 0
    page.value = 1
    failed.value = loaded.value = false
  }

  async function load(nextPage: number) {
    // 一次加载和自动重试使用同一份筛选条件。
    const filters = options.criteria()
    const { mode, query, sort, year, month } = filters
    if (mode === 'idle' || (mode === 'search' && !query.trim())) return
    const current = ++requestId
    const hadData = (mode === 'novel' ? novels.value : results.value).length > 0
    loading.value = true
    failed.value = loaded.value = false

    function fail(error?: CommandError) {
      loaded.value = hadData
      failed.value = !hadData
      options.onFailure(hadData, error)
    }

    try {
      if (mode === 'novel') {
        const response = await retryResult(() => commands.getNovelList('mr', 1))
        if (current !== requestId) return
        if (response.status === 'error') return fail(response.error)
        novels.value = response.data.list ?? []
        results.value = []
        total.value = response.data.total
        page.value = 1
        loaded.value = true
        return
      }

      if (mode === 'weekly') {
        const response = await retryResult(() =>
          commands.getSerialization(filters.weeklyType, filters.weeklyDate, nextPage),
        )
        if (current !== requestId) return
        if (response.status === 'error') return fail(response.error)
        results.value = response.data.list.map(({ id, name, author, is_favorite }) =>
          ({ id, name, author, isFavorite: is_favorite }),
        )
        total.value = response.data.total
      } else if (mode === 'search') {
        const response = await retryResult(() => commands.search(query, nextPage, sort, year || null, month || null))
        if (current !== requestId) return
        if (response.status === 'error') return fail(response.error)
        if ('Comic' in response.data) return options.onComic(response.data.Comic)
        results.value = response.data.SearchResult.content
        total.value = response.data.SearchResult.total
      } else {
        const slug = mode === 'ranking' ? filters.rankingCategory : mode === 'category' ? filters.category : undefined
        const order = mode === 'ranking' ? filters.rankingOrder : sortToOrder(sort)
        const response = await retryResult(() => commands.getRanking(slug ?? LATEST_CATEGORY_SLUG, order, nextPage))
        if (current !== requestId) return
        if (response.status === 'error') return fail(response.error)
        results.value = response.data.content
        total.value = response.data.total
      }
      novels.value = []
      page.value = nextPage
      loaded.value = true
      options.onCardsReady()
    } catch (error) {
      console.error(error)
      if (current === requestId) fail()
    } finally {
      if (current === requestId) loading.value = false
    }
  }

  return { results, novels, total, page, loading, failed, loaded, load, clearResults, invalidate }
}
