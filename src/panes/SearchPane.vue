<script setup lang="ts">
import { useUndoMessage } from '../useUndoMessage.ts'
import FavoriteTagLabel from '../components/FavoriteTagLabel.vue'
import { useTagManagement } from '../search/useTagManagement.ts'
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import { showError } from '../errors.ts'
import { commands, SearchSort } from '../bindings.ts'
import { queryTags, toggleQueryTag, type Operator } from '../search/queryTags.ts'
import { scrollListToTop } from '../listScroll.ts'
import { NButton, NDropdown, NIcon, NInput, NInputGroup, NPagination, NSelect, SelectProps, useMessage } from 'naive-ui'
import ComicCard from '../components/ComicCard.vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { PhClockCounterClockwise, PhMagnifyingGlass, PhTag } from '@phosphor-icons/vue'
import { useStore } from '../store.ts'
import { useI18n } from '../i18n.ts'
import { loadOfficialCategories } from '../search/officialCategories.ts'
import { useFavoriteTags } from '../search/useFavoriteTags.ts'
import { useLocalTags } from '../localTags.ts'
import { tagExpandLabel } from '../tagCloudPaging.ts'

const showUndo = useUndoMessage()
const store = useStore()
const { t, locale } = useI18n()
const message = useMessage()

const HISTORY_KEY = 'search:history'
const MAX_HISTORY = 20

const sortOptions = computed<SelectProps['options']>(() => [
  { label: t('search.newest'), value: 'Latest' },
  { label: t('search.mostView'), value: 'View' },
  { label: t('search.mostPicture'), value: 'Picture' },
  { label: t('search.mostLike'), value: 'Like' },
])

const searchInput = ref<string>('')
const searching = ref<boolean>(false)
const operator = ref<Operator>()
const applied = computed(() => queryTags(searchInput.value))
let requestId = 0
const sortSelected = ref<SearchSort>('Latest')
const searchPage = ref<number>(1)
// 翻页沿用已提交的关键词，输入框可先编辑下一次搜索。
const submittedKeyword = ref('')
const listRef = ref<HTMLElement>()

// 官方分类树 + 常用标签（/categories）
const categoryResp = computed(() => store.categoryResp)
const categorySelected = ref<string | null>(null)
/// 正在浏览的官方分类（slug）：为 null 表示普通关键词搜索
const browsingCategorySlug = ref<string | null>(null)
const browsingCategoryName = ref<string>('')
/// 常用标签区（整块）展开状态：跟当前视图绑定——回首页展开、真正搜索/分类浏览时收起，用户点标题也可手动切换
const officialTagsExpanded = ref<boolean>(true)

// 年月筛选
const currentYear = new Date().getFullYear()
const yearOptions = computed<SelectProps['options']>(() => [
  { label: t('search.yearAll'), value: 0 },
  ...Array.from({ length: 12 }, (_, index) => ({
    label: t('search.year', { year: currentYear - index }),
    value: currentYear - index,
  })),
])
const monthOptions = computed<SelectProps['options']>(() => [
  { label: t('search.monthAll'), value: 0 },
  ...Array.from({ length: 12 }, (_, index) => ({ label: t('search.month', { month: index + 1 }), value: index + 1 })),
])
const yearSelected = ref<number>(0)
const monthSelected = ref<number>(0)

// 搜索历史
const history = ref<string[]>([])

const { editingTags, removeFavoriteTag, library } = useTagManagement()
const tagsVisible = () => store.currentTabName === 'search' && officialTagsExpanded.value
const favoriteTags = useFavoriteTags(tagsVisible)
watch(tagsVisible, (visible) => {
  if (!visible) editingTags.value = false
})
const { tags: localTags, tagPaging: localTagPaging, loadLocalTags } = useLocalTags()

/// 本地标签云分页：初始 30 个，每次「展开更多」+50，收起回 30；官方标签区仍是整块展开/收起
const {
  visible: visibleLocalTags,
  remaining: remainingLocalTags,
  hasMore: hasMoreLocalTags,
  canCollapse: canCollapseLocalTags,
  loadMore: loadMoreLocalTags,
  collapse: collapseLocalTags,
} = localTagPaging

/// 标签区一起跟当前视图走：首页（关键词为空）展开官方标签区，搜索/分类浏览收起；
/// 本地标签云不整块展开，只会被收起回初始 30 个
function setTagsExpanded(expanded: boolean) {
  officialTagsExpanded.value = expanded
  if (!expanded) {
    collapseLocalTags()
  }
}

const tagsHeaderText = computed(() => {
  const official = categoryResp.value?.blocks.reduce((sum, block) => sum + block.content.length, 0) ?? 0
  const local = localTags.value.length
  return local > 0 ? t('search.popularTagsWithLocal', { official, local }) : t('search.popularTags', { official })
})

// 每次回到搜索页时刷新一次（后端索引里已有缓存，代价很小）
watch(
  () => store.currentTabName,
  () => {
    if (store.currentTabName !== 'search') {
      return
    }
    void loadLocalTags()
  },
)

// 别的页面点了作者名：填进搜索框并直接搜
watch(
  () => store.pendingSearch,
  (keyword) => {
    if (keyword === undefined) {
      return
    }
    store.pendingSearch = undefined
    searchInput.value = keyword
    void search(keyword, 1, sortSelected.value)
  },
)

const searchPageCount = computed(() => {
  const PAGE_SIZE = 80
  if (store.searchResult === undefined) {
    return 0
  }
  return Math.ceil(store.searchResult.total / PAGE_SIZE)
})

const ALL_CATEGORY_SLUG = '0'

// 分类条目：每项有唯一 key（同名子分类如「汉化」在多个主分类下重复，不能拿名字当 value）
// - 顶层分类带 categorySlug，走官方分类浏览接口 /categories/filter?c=<slug>
// - 「最新A漫」在官方接口里是空节点（slug 为空、没有子分类），等价于「全部漫画」
const categoryEntries = computed(() => {
  const categories = categoryResp.value?.categories ?? []
  const entries: {
    key: string
    keyword: string
    groupLabel: string
    label: string
    categorySlug?: string
  }[] = []

  for (const category of categories) {
    if (category.name === '') {
      continue
    }
    const groupLabel = category.totalAlbums > 0 ? `${category.name}(${category.totalAlbums})` : category.name
    // 空 slug 的节点（最新A漫）用 c=0，也就是全部漫画
    const categorySlug = category.slug === '' ? ALL_CATEGORY_SLUG : category.slug

    entries.push({
      key: `c:${category.id}`,
      keyword: category.name,
      groupLabel,
      label:
        category.slug === ''
          ? t('search.categoryAll', { name: category.name })
          : t('search.categoryWhole', { name: category.name }),
      categorySlug,
    })

    for (const sub of category.subCategories) {
      entries.push({
        key: `s:${category.id}:${sub.cid}`,
        keyword: sub.name,
        groupLabel,
        label: `${category.name} · ${sub.name}`,
      })
    }
  }

  return entries
})

const categoryEntryByKey = computed(() => new Map(categoryEntries.value.map((entry) => [entry.key, entry])))

const categoryOptions = computed<SelectProps['options']>(() => {
  const groups = new Map<string, SelectProps['options']>()
  for (const entry of categoryEntries.value) {
    const children = groups.get(entry.groupLabel) ?? []
    children.push({ label: entry.label, value: entry.key })
    groups.set(entry.groupLabel, children)
  }

  return [...groups.entries()].map(([label, children]) => ({
    type: 'group' as const,
    label,
    key: `group-${label}`,
    children,
  }))
})

const historyOptions = computed(() =>
  history.value.length === 0
    ? [{ label: t('search.noHistory'), key: 'empty', disabled: true }]
    : [
        ...history.value.map((keyword) => ({ label: keyword, key: 'query:' + keyword })),
        { type: 'divider' as const, key: 'divider' },
        { label: t('search.clearHistory'), key: '__clear__' },
      ],
)

onMounted(async () => {
  void loadLocalTags()

  try {
    const saved = localStorage.getItem(HISTORY_KEY)
    if (saved !== null) {
      const parsed = JSON.parse(saved)
      if (Array.isArray(parsed)) {
        history.value = parsed.filter((item) => typeof item === 'string').slice(0, MAX_HISTORY)
      }
    }
  } catch {
    // 忽略
  }

  const language = locale.value
  await loadOfficialCategories(language, (data) => {
    if (locale.value === language) store.categoryResp = data
  })
})

function saveHistory() {
  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify(history.value))
  } catch {
    // 忽略
  }
}

function pushHistory(keyword: string) {
  const trimmed = keyword.trim()
  if (trimmed === '') {
    return
  }
  history.value = [trimmed, ...history.value.filter((item) => item !== trimmed)].slice(0, MAX_HISTORY)
  saveHistory()
}

function onHistorySelect(key: string) {
  if (key === '__clear__') {
    const before = history.value
    history.value = []
    saveHistory()
    showUndo(t('undo.historyAll'), () => {
      history.value = [...new Set([...history.value, ...before])].slice(0, MAX_HISTORY)
      saveHistory()
      return true
    })
    return
  }
  if (!key.startsWith('query:')) return
  searchInput.value = key.slice(6)
  if (!operator.value) void search(searchInput.value, 1, sortSelected.value)
}

// 仅保留最近一次划词搜索前的结果，返回无需重新请求或重排列表。
let restoreSearch: (() => void) | undefined
function rememberSearch() {
  const result = store.searchResult
  const top = listRef.value?.scrollTop ?? 0
  const input = searchInput.value
  const query = submittedKeyword.value
  const category = categorySelected.value
  const slug = browsingCategorySlug.value
  const name = browsingCategoryName.value
  const page = searchPage.value
  const expanded = officialTagsExpanded.value
  const year = yearSelected.value
  const month = monthSelected.value
  const sort = sortSelected.value
  restoreSearch = () => {
    requestId++
    searching.value = false
    store.searchResult = result
    searchInput.value = input
    submittedKeyword.value = query
    categorySelected.value = category
    browsingCategorySlug.value = slug
    browsingCategoryName.value = name
    searchPage.value = page
    yearSelected.value = year
    monthSelected.value = month
    sortSelected.value = sort
    setTagsExpanded(expanded)
    void nextTick(() => { if (listRef.value) listRef.value.scrollTop = top })
  }
  resetFilters()
}

function home() {
  restoreSearch = undefined
  if (listRef.value) listRef.value.scrollTop = 0
  requestId++
  searching.value = false
  searchInput.value = ''
  searchPage.value = 1
  submittedKeyword.value = ''
  store.searchResult = undefined
  operator.value = undefined
  resetFilters()
  setTagsExpanded(true)
}

async function search(keyword: string, page: number, sort: SearchSort) {
  const trimmed = keyword.trim()
  if (!trimmed) return home()
  const id = ++requestId
  operator.value = undefined
  categorySelected.value = null
  browsingCategorySlug.value = null
  browsingCategoryName.value = ''
  setTagsExpanded(false)
  searching.value = true
  submittedKeyword.value = trimmed
  if (page === 1) pushHistory(trimmed)
  try {
    const result = await commands.search(trimmed, page, sort, yearSelected.value || null, monthSelected.value || null)
    if (id !== requestId) return
    if (result.status === 'error') {
      showError(result.error)
      store.searchResult = undefined
      setTagsExpanded(true)
      return
    }
    if ('Comic' in result.data) {
      home()
      store.pickComic(result.data.Comic)
      return
    }
    searchPage.value = page
    store.searchResult = result.data.SearchResult
    if (!store.searchResult.content.length) {
      setTagsExpanded(true)
    }
  } catch (error) {
    if (id !== requestId) return
    message.error(String(error))
    store.searchResult = undefined
    setTagsExpanded(true)
  } finally {
    if (id === requestId) {
      searching.value = false
      await nextTick()
      scrollListToTop(listRef.value)
    }
  }
}

/// 搜索排序 → 官方分类接口的排序参数（实测 mr/mp/tf/mv 都通用）
function sortToOrder(sort: SearchSort): string {
  switch (sort) {
    case 'Latest':
      return 'mr'
    case 'View':
      return 'mv'
    case 'Picture':
      return 'mp'
    case 'Like':
      return 'tf'
  }
}

/// 分类浏览：走官方 /categories/filter 接口按 slug 拉列表
/// - 官方接口不吃年月筛选，切分类浏览时年月不参与
async function browseCategory(slug: string, page: number, sort: SearchSort) {
  const id = ++requestId
  operator.value = undefined
  setTagsExpanded(false)
  searching.value = true
  searchPage.value = page

  try {
    const result = await commands.getRanking(slug, sortToOrder(sort), page)
    if (id !== requestId) return
    if (result.status === 'error') {
      showError(result.error)
      store.searchResult = undefined
      setTagsExpanded(true)
      return
    }
    store.searchResult = result.data
    if (!result.data.content.length) {
      setTagsExpanded(true)
    }
  } catch (error) {
    if (id !== requestId) return
    message.error(String(error))
    store.searchResult = undefined
    setTagsExpanded(true)
  } finally {
    if (id === requestId) {
      searching.value = false
      await nextTick()
      scrollListToTop(listRef.value)
    }
  }
}

/// 点击分类：
/// - 顶层分类走官方分类接口（关键词搜索搜不到分类本身，比如"最新A漫"）
/// - 子分类官方接口没有对应参数（sub/tag/CID 都无效），仍然按名字搜
function onCategorySelect(key: string | null) {
  categorySelected.value = key

  if (key === null || key === '') {
    home()
    return
  }

  const entry = categoryEntryByKey.value.get(key)
  if (entry === undefined) {
    return
  }

  if (entry.categorySlug !== undefined) {
    yearSelected.value = 0
    monthSelected.value = 0
    submittedKeyword.value = ''
    browsingCategorySlug.value = entry.categorySlug
    browsingCategoryName.value = entry.keyword
    searchInput.value = ''
    void browseCategory(entry.categorySlug, 1, sortSelected.value)
    return
  }

  browsingCategorySlug.value = null
  browsingCategoryName.value = ''
  searchInput.value = entry.keyword
  void search(entry.keyword, 1, sortSelected.value)
}

/// 翻页：分类浏览和关键词搜索走不同接口
function loadPage(page: number) {
  if (browsingCategorySlug.value !== null) {
    void browseCategory(browsingCategorySlug.value, page, sortSelected.value)
    return
  }

  void search(submittedKeyword.value, page, sortSelected.value)
}

const keywordTokens = computed(
  () =>
    new Set(
      searchInput.value
        .trim()
        .split(/\s+/)
        .map((token) => token.replace(/^[+-]/, ''))
        .filter(Boolean),
    ),
)
function chooseOperator(next: Operator) {
  operator.value = operator.value === next ? undefined : next
  setTagsExpanded(true)
}
function onTagClick(tag: string) {
  searchInput.value = operator.value ? toggleQueryTag(searchInput.value, tag, operator.value) : tag
  if (!operator.value) void search(searchInput.value, 1, sortSelected.value)
}
function removeTag(token: string) {
  searchInput.value = searchInput.value
    .split(/\s+/)
    .filter((part) => part !== token)
    .join(' ')
    .trim()
  if (!operator.value) void search(searchInput.value, 1, sortSelected.value)
}
function refreshSearch() {
  if (operator.value) return
  if (browsingCategorySlug.value || submittedKeyword.value) loadPage(1)
  else if (searchInput.value.trim()) void search(searchInput.value, 1, sortSelected.value)
}

function onYearChange(value: number) {
  yearSelected.value = value
  refreshSearch()
}

function onMonthChange(value: number) {
  monthSelected.value = value
  refreshSearch()
}

function clearFilters() {
  if (browsingCategorySlug.value !== null) return home()
  resetFilters()
  refreshSearch()
}
function toggleTagList() {
  operator.value = undefined
  setTagsExpanded(!officialTagsExpanded.value)
}
function resetFilters() {
  categorySelected.value = null
  browsingCategorySlug.value = null
  browsingCategoryName.value = ''
  yearSelected.value = 0
  monthSelected.value = 0
}
defineExpose({
  home,
  rememberSearch,
  back() {
    if (restoreSearch) {
      restoreSearch()
      restoreSearch = undefined
      return true
    }
    if (!store.searchResult && !searching.value) return false
    home()
    return true
  },
})
</script>

<template>
  <div class="h-full flex flex-col gap-2">
    <n-input-group class="box-border px-2 pt-2">
      <n-input
        v-model:value="searchInput"
        class="flex-1 min-w-30"
        size="small"
        clearable
        :placeholder="t('search.keywordLabel')"
        @clear="home"
        @keydown.enter="!$event.isComposing && search(searchInput.trim(), 1, sortSelected)">
        <template #prefix>
          <n-icon size="16">
            <PhMagnifyingGlass />
          </n-icon>
        </template>
      </n-input>
      <n-select
        class="sort-control"
        v-model:value="sortSelected"
        :options="sortOptions"
        :show-checkmark="false"
        size="small"
        @update-value="refreshSearch" />
      <n-button
        size="small"
        :aria-pressed="operator === '+'"
        :type="operator === '+' ? 'primary' : 'default'"
        @click="chooseOperator('+')">
        ＋ {{ t('search.includeTags') }}
      </n-button>
      <n-button
        size="small"
        :aria-pressed="operator === '-'"
        :type="operator === '-' ? 'primary' : 'default'"
        @click="chooseOperator('-')">
        − {{ t('search.excludeTags') }}
      </n-button>
      <n-button
        :loading="searching"
        type="primary"
        size="small"
        class="submit-query"
        :aria-label="t('tab.search')"
        @click="search(searchInput.trim(), 1, sortSelected)">
        <template #icon>
          <n-icon size="22">
            <PhMagnifyingGlass />
          </n-icon>
        </template>
      </n-button>
    </n-input-group>

    <div ref="listRef" class="search-scroll">
      <div class="flex items-center gap-1 box-border px-2">
        <n-select
          class="w-40%"
          size="small"
          clearable
          :placeholder="t('search.categoryPlaceholder')"
          :value="categorySelected"
          :options="categoryOptions"
          :show-checkmark="false"
          @update:value="onCategorySelect" />

        <n-select
          class="w-24%"
          size="small"
          :disabled="browsingCategorySlug !== null"
          :title="browsingCategorySlug !== null ? t('desktop.categoryDates') : undefined"
          :value="yearSelected"
          :options="yearOptions"
          :show-checkmark="false"
          @update:value="onYearChange($event)" />
        <n-select
          class="w-22%"
          size="small"
          :disabled="browsingCategorySlug !== null"
          :title="browsingCategorySlug !== null ? t('desktop.categoryDates') : undefined"
          :value="monthSelected"
          :options="monthOptions"
          :show-checkmark="false"
          @update:value="onMonthChange($event)" />

        <n-dropdown trigger="click" :options="historyOptions" @select="onHistorySelect">
          <n-button size="small" :title="t('search.history')" :aria-label="t('search.history')">
            <PhClockCounterClockwise :size="17" />
          </n-button>
        </n-dropdown>
        <n-button size="small" :disabled="!yearSelected && !monthSelected && !categorySelected" @click="clearFilters">
          {{ t('search.resetFilters') }}
        </n-button>
      </div>
      <div v-if="applied.length || yearSelected || monthSelected" class="query-row">
        <button
          v-for="token in applied"
          :key="token"
          class="chosen"
          :class="{ negative: token.startsWith('-') }"
          @click="removeTag(token)">
          {{ token }} ×
        </button>
        <button v-if="yearSelected" class="chosen" @click="onYearChange(0)">
          {{ t('search.year', { year: yearSelected }) }} ×
        </button>
        <button v-if="monthSelected" class="chosen" @click="onMonthChange(0)">
          {{ t('search.month', { month: monthSelected }) }} ×
        </button>
      </div>

      <!-- 常用标签（官方 + 本地）：展开状态跟视图走（首页展开、搜索收起），用户点标题可手动覆盖 -->
      <div
        v-if="categoryResp?.blocks.length || localTags.length || favoriteTags.length"
        :class="{ 'tag-home': true, opened: officialTagsExpanded }">
        <button type="button" class="tag-toggle" :aria-expanded="officialTagsExpanded" @click="toggleTagList">
          <n-icon size="14">
            <PhTag />
          </n-icon>
          <span>{{ tagsHeaderText }}</span>
          <span class="text-gray-4">{{ officialTagsExpanded ? t('common.collapse') : t('common.expand') }}</span>
        </button>
        <div v-if="officialTagsExpanded" class="tag-groups">
          <div v-for="block in categoryResp?.blocks" :key="block.title" class="flex items-start gap-1">
            <span class="text-xs text-gray-400 shrink-0 w-18 text-right pt-0.5">{{ block.title }}</span>
            <div class="flex flex-wrap gap-1">
              <n-button
                v-for="tag in block.content"
                :key="`${block.title}-${tag}`"
                size="tiny"
                secondary
                :type="applied.includes('-' + tag) ? 'error' : keywordTokens.has(tag) ? 'primary' : 'default'"
                @click="onTagClick(tag)">
                {{ tag }}
              </n-button>
            </div>
          </div>

          <div v-if="favoriteTags.length > 0" class="flex items-start gap-1">
            <FavoriteTagLabel v-model="editingTags" class="text-xs text-gray-400 shrink-0 w-18 text-right pt-0.5" />
            <div class="flex flex-wrap items-center gap-1">
              <n-button
                v-for="tag in favoriteTags"
                :key="tag"
                size="tiny"
                secondary
                :type="applied.includes('-' + tag) ? 'error' : keywordTokens.has(tag) ? 'primary' : 'default'"
                :disabled="editingTags && library.saving"
                @click="editingTags ? removeFavoriteTag(tag) : onTagClick(tag)">
                {{ tag }}<span v-if="editingTags">&nbsp;×</span>
              </n-button>
            </div>
          </div>

          <!-- 本地标签云：来自已下载 / 已导出漫画的元数据，样式和官方标签一致，点一下就是按这个标签搜索
               默认只显示前 30 个，点「展开更多」每次再多 50 个；搜索 / 分类浏览时整块收起回 30 -->
          <div v-if="localTags.length > 0" class="flex items-start gap-1">
            <span class="text-xs text-gray-400 shrink-0 w-18 text-right pt-0.5">{{ t('search.local') }}</span>
            <div class="flex flex-wrap items-center gap-1">
              <n-button
                v-for="tag in visibleLocalTags"
                :key="`local-${tag.name}`"
                size="tiny"
                secondary
                :type="applied.includes('-' + tag.name) ? 'error' : keywordTokens.has(tag.name) ? 'primary' : 'default'"
                @click="onTagClick(tag.name)">
                {{ tag.name }}
              </n-button>
              <span
                v-if="hasMoreLocalTags"
                class="text-xs text-gray-4 cursor-pointer select-none hover:text-gray-6"
                @click="loadMoreLocalTags">
                {{ tagExpandLabel(t, remainingLocalTags) }}
              </span>
              <span
                v-if="canCollapseLocalTags"
                class="text-xs text-gray-4 cursor-pointer select-none hover:text-gray-6"
                @click="collapseLocalTags">
                {{ t('common.collapse') }}
              </span>
            </div>
          </div>
        </div>
      </div>

      <div v-if="searching" class="flex flex-col items-center gap-3 py-8 text-orange">
        <loading-spinner :size="14" />
        <span class="text-sm text-gray-500">{{ t('search.searching') }}</span>
      </div>

      <div v-if="!searching && store.searchResult?.content.length === 0" class="text-sm text-gray-500 text-center py-6">
        {{ browsingCategorySlug ? t('search.emptyCategory') : t('search.nothingFound') }}
      </div>
      <div
        v-show="!officialTagsExpanded"
        v-if="store.searchResult !== undefined && !searching"
        class="box-border px-2 comic-grid">
        <ComicCard
          v-for="comicInSearch in store.searchResult.content"
          :key="comicInSearch.id"
          :comic-id="comicInSearch.id"
          :comic-title="comicInSearch.name"
          :comic-author="comicInSearch.author"
          :comic-downloaded="comicInSearch.isDownloaded"
          :comic-download-dir="comicInSearch.comicDownloadDir"
          :is-favorite="comicInSearch.isFavorite" />
      </div>
    </div>
    <div
      v-if="searchPageCount > 0 && !searching && !officialTagsExpanded"
      class="flex items-center justify-center gap-3 box-border p-2 pt-0 mt-auto">
      <span class="text-xs text-gray-500">
        {{ browsingCategoryName === '' ? '' : t('search.resultInCategory', { name: browsingCategoryName })
        }}{{ t('search.resultTotalShort', { count: store.searchResult?.total ?? 0 }) }}
      </span>
      <n-pagination :page-count="searchPageCount" :page="searchPage" @update:page="loadPage" />
    </div>
  </div>
</template>

<style scoped>
.sort-control {
  max-width: 112px;
}
.submit-query {
  width: 64px;
}

.search-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.search-scroll > * {
  flex-shrink: 0;
}
.query-row {
  display: flex;
  align-items: center;
  padding: 0 8px;
  gap: 6px;
  flex-wrap: wrap;
  flex: none;
}
.query-row button {
  border: 0;
  border-radius: 7px;
  padding: 5px 10px;
  background: #f5f5f4;
  color: #545659;
  font-size: 13px;
  cursor: pointer;
}
.query-row button:hover,
.query-row .chosen {
  background: #fff0e3;
  color: #bb5007;
}
.tag-home {
  margin: 0 8px;
  padding-top: 8px;
  border-top: 1px solid #efefef;
  min-height: 30px;
}
.tag-toggle {
  display: flex;
  align-items: center;
  width: 100%;
  gap: 6px;
  border: 0;
  border-radius: 6px;
  padding: 4px;
  background: white;
  color: #545961;
  font-size: 13px;
  cursor: pointer;
}
.tag-toggle span:last-child {
  margin-left: auto;
  color: #777b82;
  font-size: 12px;
}
.tag-toggle:hover {
  background: #faf8f5;
}
.tag-toggle:focus-visible, .query-row button:focus-visible {
  outline: 2px solid #e47821;
  outline-offset: -2px;
}
.tag-groups {
  display: flex;
  flex-direction: column;
  padding: 7px 0 16px;
}
.tag-groups > div {
  padding: 10px 0;
  border-bottom: 1px solid #f3f3f2;
  gap: 12px;
}
.tag-groups > div > span {
  text-align: left;
  color: #585c64;
  font-weight: 600;
  padding-top: 5px;
}
.tag-groups > div > div {
  gap: 6px;
}
.tag-groups :deep(.n-button) {
  font-size: 13px;
  height: 29px;
  padding: 0 10px;
  border-radius: 7px;
}
.tag-groups :deep(.n-button:hover) {
  color: #bc5108;
  background: #fff0e3;
}
.query-row button.negative {
  background: #fff1f0;
  color: #b54747;
}
</style>
