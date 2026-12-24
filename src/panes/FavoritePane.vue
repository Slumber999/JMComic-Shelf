<script setup lang="ts">
import { enqueuePdf } from '../pdfTasks.ts'
import { useFavoriteGroups, type FavoriteGroupMeta } from '../mobile/useFavoriteGroups.ts'

import { computed, h, nextTick, ref, shallowRef, watch } from 'vue'
import { showError } from '../errors.ts'
import {
  commands,
  ComicInFavorite,
  FavoritesFolderIndex,
  FavoritesIndexComic,
  FavoriteSort,
  GetFavoriteResult,
  LocalTag,
} from '../bindings.ts'
import { scrollListToTop } from '../listScroll.ts'
import {
  DropdownOption,
  NButton,
  NDropdown,
  NIcon,
  NInput,
  NPagination,
  NSelect,
  SelectProps,
  useDialog,
  useMessage,
} from 'naive-ui'
import ComicCard from '../components/ComicCard.vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { useStore } from '../store.ts'
import { PhArrowClockwise, PhDownloadSimple, PhFileZip, PhMagnifyingGlass, PhTag } from '@phosphor-icons/vue'
import { useI18n } from '../i18n.ts'
import { tagExpandLabel, useTagCloudPaging } from '../tagCloudPaging.ts'
import { hideRareTags, RARE_TAG_MIN_COUNT } from '../hideRareTags.ts'

const store = useStore()
const { t } = useI18n()

const message = useMessage()

const sortOptions = computed<SelectProps['options']>(() => [
  { label: t('favorite.sortFavoriteTime'), value: 'FavoriteTime' },
  { label: t('favorite.sortUpdateTime'), value: 'UpdateTime' },
])

const sortSelected = ref<FavoriteSort>('FavoriteTime')
const pageSelected = ref<number>(1)
const folderIdSelected = ref<number>(0)
const listRef = ref<HTMLElement>()

// 多选：选中集合与分页无关，跨页保留
const selectedIds = ref<Set<number>>(new Set())
const selectedCount = computed(() => selectedIds.value.size)

const busy = ref<boolean>(false)
const loading = ref(false)

/// 展示层每页 40 条（卡片模式）
const PAGE_SIZE = 40
/// 服务端 get_favorite_folder 每页固定约 20 条，所以一页 40 条要并发取两个服务端页
const SERVER_PAGES_PER_PAGE = 2

const dialog = useDialog()

/// 搜索索引：当前收藏夹本地索引的缓存，换收藏夹/排序时清空后重读
const favoritesIndex = ref<FavoritesFolderIndex | null>(null)
/// 正在全量建立索引（搜索框转圈用）
const indexBuilding = ref<boolean>(false)
/// 正在「同步收藏夹 + 增量更新索引」
const syncing = ref<boolean>(false)
const keyword = ref<string>('')

/// 一次「筛选 / 继续核对」最多核对多少本（和多关键词搜索的核对上限一致）
const TAG_CHECK_BUDGET = 240
/// 分小批回报进度：一小批核对完就刷新结果和进度，不用干等整轮
const TAG_CHECK_CHUNK = 60
/// 官方标签结果集最多翻多少页；翻不到结尾就说明不完整，不能拿来排除漫画
const OFFICIAL_TAG_MAX_PAGES = 12
/// 官方搜索每页条数
const OFFICIAL_PAGE_SIZE = 80

/// 常用标签抽屉：默认收起，触发筛选后自动收起
const tagsExpanded = ref<boolean>(false)
/// 抽屉里正在勾选的标签（单选多选都行，多选 = 同时包含）
const tagSelection = ref<Set<string>>(new Set())
/// 已经生效的筛选标签（点「筛选」时提交）
let pendingTags = false
const appliedTags = ref<string[]>([])
/// 标签云：只统计已取到标签的漫画，按出现次数倒序
const favoriteTags = shallowRef<LocalTag[]>([])
/// comicId -> 标签（后端持久化，收藏夹筛选和多关键词搜索共用这一份）
const comicTags = shallowRef<Map<number, string[]>>(new Map())
/// 索引里的漫画总数 / 其中已经取到标签的本数
const tagTotal = ref<number>(0)
const tagCached = ref<number>(0)
/// 正在核对标签
const tagChecking = ref<boolean>(false)
const tagCheckCancelled = ref<boolean>(false)
const tagCheckFailed = ref<number>(0)
/// 本会话里已经确认过「首次核对」代价的收藏夹
/// 官方标签结果集：tag -> { ids, complete }；complete=翻到了结尾，可以零请求排除漫画
const officialTagSets = shallowRef<Map<string, { ids: Set<number>; complete: boolean }>>(new Map())

/// 关键词过滤后的索引条目
const keywordComics = computed<FavoritesIndexComic[]>(() => {
  const comics = favoritesIndex.value?.comics ?? []
  const kw = keyword.value.trim().toLowerCase()
  if (kw === '') {
    return comics
  }
  return comics.filter(
    (comic) =>
      comic.name.toLowerCase().includes(kw) || comic.author.toLowerCase().includes(kw) || String(comic.id).includes(kw),
  )
})

/// 官方标签结果集完整翻过、这本却不在里面：它一定没有这个标签，零请求排除
function isExcludedByOfficial(comicId: number, tags: string[]): boolean {
  for (const tag of tags) {
    const official = officialTagSets.value.get(tag)
    if (official !== undefined && official.complete && !official.ids.has(comicId)) {
      return true
    }
  }
  return false
}

/// 标签筛选的候选：关键词过滤后，再用官方标签结果集排掉肯定没有该标签的本
const tagCandidates = computed<FavoritesIndexComic[]>(() => {
  const tags = appliedTags.value
  if (tags.length === 0) {
    return keywordComics.value
  }
  return keywordComics.value.filter((comic) => !isExcludedByOfficial(comic.id, tags))
})

/// 候选里还没有标签可判定的本：这些才要逐本请求详情
const tagUnknownComics = computed<FavoritesIndexComic[]>(() => {
  if (appliedTags.value.length === 0) {
    return []
  }
  return tagCandidates.value.filter((comic) => comicTags.value.get(comic.id) === undefined)
})

/// 标签命中：已有的标签同时包含所有选中标签（多选 = AND）
const tagHitComics = computed<FavoritesIndexComic[]>(() => {
  const tags = appliedTags.value
  if (tags.length === 0) {
    return tagCandidates.value
  }
  return tagCandidates.value.filter((comic) => {
    const own = comicTags.value.get(comic.id)
    return own !== undefined && tags.every((tag) => own.includes(tag))
  })
})

/// 关键词和标签任一非空就算在筛选
const filterActive = computed(() => keyword.value.trim() !== '' || appliedTags.value.length > 0)

/// 命中列表；没筛选时返回 undefined，表示照常显示服务端那一页
const filteredIndexComics = computed<FavoritesIndexComic[] | undefined>(() =>
  filterActive.value ? tagHitComics.value : undefined,
)

/// 这次要核对哪些本：选了标签就是候选里没核对过的，没选标签（先攒标签）就是整层里缺标签的
const tagCheckQueue = computed<FavoritesIndexComic[]>(() => {
  if (appliedTags.value.length > 0) {
    return tagUnknownComics.value
  }
  return (favoritesIndex.value?.comics ?? []).filter((comic) => comicTags.value.get(comic.id) === undefined)
})

/// 设置里可隐藏冷门标签：只影响标签筛选的展示
const filteredFavoriteTags = computed(() => {
  const tags = favoriteTags.value.filter(
    (tag) => tagSelection.value.has(tag.name) || !hideRareTags.value || tag.count >= RARE_TAG_MIN_COUNT,
  )
  return tags.sort((a, b) => Number(tagSelection.value.has(b.name)) - Number(tagSelection.value.has(a.name)))
})

/// 标签云分页：初始 30 个，每次「展开更多」+50，收起回 30
const {
  visible: visibleFavoriteTags,
  remaining: remainingFavoriteTags,
  hasMore: hasMoreFavoriteTags,
  canCollapse: canCollapseFavoriteTags,
  loadMore: loadMoreFavoriteTags,
  collapse: collapseFavoriteTags,
} = useTagCloudPaging(filteredFavoriteTags)

/// 进度必须说人话：没选标签时报「攒了多少」，选了标签时报「核对了多少、命中多少」
const tagProgressText = computed(() => {
  if (appliedTags.value.length === 0) {
    return t('favorite.tags.fetching', { done: tagCached.value, total: tagTotal.value })
  }
  const total = tagCandidates.value.length
  const hits = tagHitComics.value.length
  if (tagUnknownComics.value.length === 0) {
    return t('favorite.tags.checkDone', { total, hits })
  }
  return t('favorite.tags.checkProgress', {
    checked: total - tagUnknownComics.value.length,
    total,
    hits,
  })
})

/// 索引里只有编号/标题/作者，其余字段按默认值补齐（空下载目录会回落到在线封面）
const displayedComics = computed<ComicInFavorite[]>(() => {
  const hits = filteredIndexComics.value
  if (hits === undefined) {
    return store.getFavoriteResult?.list ?? []
  }
  return hits.map((comic) => ({
    id: comic.id,
    name: comic.name,
    author: comic.author,
    description: null,
    latestEp: null,
    latestEpAid: null,
    image: '',
    category: { id: null, title: null },
    categorySub: { id: null, title: null },
    isDownloaded: false,
    isExported: false,
    comicDownloadDir: '',
  }))
})

const favoritePageCount = computed(() => {
  if (store.getFavoriteResult === undefined) {
    return 0
  }
  return Math.ceil(store.getFavoriteResult.total / PAGE_SIZE)
})
const folderOptions = computed<SelectProps['options']>(() => [
  { label: t('favorite.allFolders'), value: 0 },
  ...(store.getFavoriteResult?.folderList || []).map((folder) => ({
    label: folder.name,
    value: parseInt(folder.FID),
  })),
])

watch(
  () => store.userProfile,
  async () => {
    if (store.userProfile === undefined) {
      store.getFavoriteResult = undefined
      selectedIds.value.clear()
      clearIndexSearch()
      return
    }
    await getFavourite(0, 1, 'FavoriteTime')
    // 换账号就是另一份索引文件，缓存、关键词和标签都要重来
    clearIndexSearch()
    await loadFavoritesIndex()
    if (favoritesIndex.value !== null) {
      await loadFavoriteTags()
    }
  },
  { immediate: true },
)

async function getFavourite(folderId: number, page: number, sort: FavoriteSort) {
  if (store.userProfile === undefined) {
    return
  }
  folderIdSelected.value = folderId
  sortSelected.value = sort
  pageSelected.value = page
  loading.value = true
  // 一页 40 条 = 服务端两页（每页约 20 条）：两页并发发出，再按页序拼起来
  const firstServerPage = (page - 1) * SERVER_PAGES_PER_PAGE + 1
  const results = await Promise.all(
    Array.from({ length: SERVER_PAGES_PER_PAGE }, (_, index) =>
      commands.getFavoriteFolder(folderId, firstServerPage + index, sort),
    ),
  )
  loading.value = false
  const pages: GetFavoriteResult[] = []
  for (const result of results) {
    if (result.status === 'error') {
      console.error(result.error)
      showError(result.error)
      return
    }
    pages.push(result.data)
  }
  const firstPage = pages[0]
  if (firstPage === undefined) {
    return
  }
  const seenIds = new Set<number>()
  const list = pages
    .flatMap((data) => data.list)
    .filter((comic) => (seenIds.has(comic.id) ? false : (seenIds.add(comic.id), true)))
  // count 仍是服务端的每页条数（索引规模估算要用它），只有 list 是合并后的
  store.getFavoriteResult = { ...firstPage, list }
}

/// 换页/换筛选：取完数据后把列表滚回顶部
async function changePage(page: number) {
  await getFavourite(folderIdSelected.value, page, sortSelected.value)
  await nextTick()
  scrollListToTop(listRef.value)
}

/// 换收藏夹/排序：索引缓存、关键词和标签一起作废，再读一次新收藏夹的
async function changeFilter(folderId: number, sort: FavoriteSort) {
  endPicking()
  await getFavourite(folderId, 1, sort)
  clearIndexSearch()
  await loadFavoritesIndex()
  if (favoritesIndex.value !== null) {
    await loadFavoriteTags()
  }
  await nextTick()
  scrollListToTop(listRef.value)
}

/// 收藏状态变化后刷新：保持当前收藏夹、排序与页码，别把用户踢回第一页
async function refreshFavourite() {
  await getFavourite(folderIdSelected.value, pageSelected.value, sortSelected.value)

  // 本页最后一条被取消收藏时页码会越界，退回最后一页
  if (favoritePageCount.value > 0 && pageSelected.value > favoritePageCount.value) {
    await getFavourite(folderIdSelected.value, favoritePageCount.value, sortSelected.value)
  }

  // 在本应用里取消收藏会立刻从索引移除，缓存跟着读一次本地文件
  if (favoritesIndex.value !== null) {
    await loadFavoritesIndex()
  }
}

/// 同步收藏夹（服务端）+ 增量更新索引；只有已经建过索引的收藏夹才顺手更新
async function syncFavoriteFolder() {
  // 「当前收藏夹」按点击时的选择算：同步会把列表重置回「全部收藏」
  const folderId = folderIdSelected.value
  const indexExisted = favoritesIndex.value !== null

  syncing.value = true
  try {
    const syncResult = await commands.syncFavoriteFolder()
    if (syncResult.status === 'error') {
      console.error(syncResult.error)
      showError(syncResult.error)
      return
    }
    await changeFilter(0, 'FavoriteTime')
    message.success(t('favorite.synced'))

    if (!indexExisted) {
      return
    }
    const indexResult = await commands.updateFavoritesIndex(folderId)
    if (indexResult.status === 'error') {
      console.error(indexResult.error)
      showError(indexResult.error)
      return
    }
    await loadFavoritesIndex()
    message.success(t('favorite.index.updated', { added: indexResult.data.added }))
  } finally {
    syncing.value = false
  }
}

/// 读本地索引文件（不是网络请求），没有索引就是 null
async function loadFavoritesIndex() {
  if (store.userProfile === undefined) {
    return
  }
  favoritesIndex.value = await commands.getFavoritesIndex(folderIdSelected.value)
}

/// 读标签快照：纯本地读缓存文件，不发请求
async function loadFavoriteTags() {
  const snapshot = await commands.getFavoritesTags(folderIdSelected.value)
  favoriteTags.value = snapshot.tags
  comicTags.value = new Map(snapshot.comics.map((comic) => [comic.id, comic.tags]))
  tagTotal.value = snapshot.total
  tagCached.value = snapshot.cached
}

/// 索引缓存、关键词和标签一起作废
function clearIndexSearch() {
  pendingTags = false
  keyword.value = ''
  favoritesIndex.value = null
  appliedTags.value = []
  tagSelection.value = new Set()
  favoriteTags.value = []
  comicTags.value = new Map()
  tagTotal.value = 0
  tagCached.value = 0
  tagCheckFailed.value = 0
  // 换收藏夹/账号了：还在跑的核对立刻停，别让它继续拉旧索引里的漫画
  tagCheckCancelled.value = true
  officialTagSets.value = new Map()
}

/// 展开/收起抽屉：展开时读一次本地缓存，并把已经生效的筛选带进勾选里
async function toggleTagsDrawer() {
  tagsExpanded.value = !tagsExpanded.value
  if (!tagsExpanded.value) {
    return
  }
  if (favoritesIndex.value === null) {
    // 索引可能已经在配置页建好了，先读一次本地文件再决定
    await loadFavoritesIndex()
  }
  if (favoritesIndex.value === null) {
    return
  }
  await loadFavoriteTags()
  tagSelection.value = new Set(appliedTags.value)
}

/// 点一个标签：选中/取消（多选 = 同时包含这些标签）
function toggleTag(tag: string) {
  const next = new Set(tagSelection.value)
  if (next.has(tag)) {
    next.delete(tag)
  } else {
    next.add(tag)
  }
  tagSelection.value = next
  void applyTagFilter()
}

// 本地索引即时过滤，后台串行补齐最后一次选择的标签。
async function applyTagFilter() {
  appliedTags.value = [...tagSelection.value]
  pendingTags = appliedTags.value.length > 0
  tagCheckCancelled.value = true
  await nextTick()
  scrollListToTop(listRef.value)
  if (!tagChecking.value && pendingTags) await startTagCheck()
}
function clearTagFilter() {
  tagSelection.value = new Set()
  void applyTagFilter()
}
watch(tagChecking, (busy) => {
  if (!busy && pendingTags) void startTagCheck()
})
function setOfficialTagSet(tag: string, ids: Set<number>, complete: boolean) {
  const next = new Map(officialTagSets.value)
  next.set(tag, { ids, complete })
  officialTagSets.value = next
}

/// 官方标签通道：按标签名搜官方，结果集能完整翻完时就能零请求排除「肯定没有这个标签」的漫画
/// - 官方搜索按关键词命中（标题 / 作者 / 标签），结果集是「有这个标签」的超集，不在里面的可以排除
/// - 只有翻到结尾（某页不满）才算完整；到页数上限、或一条结果都没有，都不用排除（宁可不加速也不错杀）
async function resolveOfficialTagSets(tags: string[]) {
  for (const tag of tags) {
    if (tagCheckCancelled.value) return
    if (officialTagSets.value.has(tag)) {
      continue
    }
    setOfficialTagSet(tag, new Set<number>(), false)

    const probe = await commands.search(tag, 1, 'Latest', null, null)
    if (probe.status === 'error' || !('SearchResult' in probe.data)) {
      continue
    }
    const first = probe.data.SearchResult
    if (first.content.length === 0 || first.total > OFFICIAL_TAG_MAX_PAGES * OFFICIAL_PAGE_SIZE) {
      continue
    }

    const ids = new Set(first.content.map((comic) => comic.id))
    let complete = first.content.length < OFFICIAL_PAGE_SIZE
    let page = 1
    while (!complete && page < OFFICIAL_TAG_MAX_PAGES && !tagCheckCancelled.value) {
      page += 1
      const more = await commands.search(tag, page, 'Latest', null, null)
      if (more.status === 'error' || !('SearchResult' in more.data)) {
        break
      }
      const content = more.data.SearchResult.content
      content.forEach((comic) => ids.add(comic.id))
      complete = content.length < OFFICIAL_PAGE_SIZE
    }
    if (tagCheckCancelled.value) {
      officialTagSets.value.delete(tag)
      return
    }
    setOfficialTagSet(tag, ids, complete)
  }
}

/// 开始筛选核对：先走官方标签通道收窄，再看还剩多少本要逐本取详情
async function startTagCheck() {
  pendingTags = false
  if (tagChecking.value) {
    return
  }
  tagCheckFailed.value = 0
  tagCheckCancelled.value = false
  tagChecking.value = true
  try {
    await resolveOfficialTagSets(appliedTags.value)
  } finally {
    tagChecking.value = false
  }
  await scheduleTagCheck()
}

/// 继续核对下一批；还没选标签时它就是「先攒一批标签」（同样有上限）
async function continueTagCheck() {
  if (tagChecking.value) {
    return
  }
  tagCheckFailed.value = 0
  tagCheckCancelled.value = false
  await scheduleTagCheck()
}

async function scheduleTagCheck() {
  if (tagCheckCancelled.value) return
  if (tagCheckQueue.value.length === 0) {
    return
  }
  await runTagCheck()
}

/// 分批核对标签：一次最多 TAG_CHECK_BUDGET 本，每小批回报一次进度，可随时停止
async function runTagCheck() {
  if (tagChecking.value) {
    return
  }
  tagChecking.value = true
  try {
    let budget = TAG_CHECK_BUDGET
    while (!tagCheckCancelled.value && budget > 0) {
      const ids = tagCheckQueue.value.slice(0, Math.min(TAG_CHECK_CHUNK, budget)).map((comic) => comic.id)
      if (ids.length === 0) {
        break
      }
      const result = await commands.fetchComicTags(ids, ids.length)
      budget -= ids.length
      if (result.status === 'error') {
        console.error(result.error)
        showError(result.error)
        break
      }
      tagCheckFailed.value += result.data.failed
      await loadFavoriteTags()
      // 一本都没取到：多半是网络或登录问题，别在这儿无限转
      if (result.data.fetched === 0) {
        break
      }
    }
  } finally {
    tagChecking.value = false
  }
}

function cancelTagCheck() {
  tagCheckCancelled.value = true
  message.info(t('favorite.tags.fetchStopped'))
}

/// 首次建立索引的规模估算：页数按接口返回的每页条数折算
const indexEstimate = computed(() => {
  const total = Number(store.getFavoriteResult?.total ?? 0)
  const perPage = store.getFavoriteResult?.count ?? 0
  return { total, pages: perPage > 0 ? Math.ceil(total / perPage) : 0 }
})

const indexPromptDismissed = new Set<number>()

async function onSearchFocus() {
  if (indexBuilding.value) {
    return
  }
  if (favoritesIndex.value === null) {
    // 配置页可能刚建过，先读一次本地文件再决定要不要提示
    await loadFavoritesIndex()
  }
  if (favoritesIndex.value !== null) {
    return
  }
  if (indexPromptDismissed.has(folderIdSelected.value)) {
    return
  }

  const { total, pages } = indexEstimate.value
  dialog.warning({
    title: t('favorite.index.buildTitle'),
    content: () =>
      h('div', { class: 'flex flex-col gap-1' }, [
        h('div', t('favorite.index.buildScope')),
        h('div', t('favorite.index.buildTime', { total, pages })),
        h('div', t('favorite.index.buildStaleNote')),
        h('div', t('favorite.index.buildRebuildNote')),
      ]),
    positiveText: t('favorite.index.buildConfirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => void buildFavoritesIndex(),
    onNegativeClick: () => indexPromptDismissed.add(folderIdSelected.value),
  })
}

/// 全量建立索引：过程里搜索框转圈，结果用 message 报
async function buildFavoritesIndex() {
  indexBuilding.value = true
  try {
    const result = await commands.buildFavoritesIndex(folderIdSelected.value)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    await loadFavoritesIndex()
    await loadFavoriteTags()
    message.success(t('favorite.index.built', { total: result.data.total }))
  } finally {
    indexBuilding.value = false
  }
}

function toggleSelect(comicId: number) {
  if (selectedIds.value.has(comicId)) {
    selectedIds.value.delete(comicId)
  } else {
    selectedIds.value.add(comicId)
  }
}

function clearSelection() {
  selectedIds.value.clear()
}

const actionOptions: DropdownOption[] = [
  { key: 'export-pdf', label: t('downloaded.exportPdf') },
  {
    label: t('favorite.download'),
    key: 'download',
    icon: () => h(NIcon, { size: 18 }, () => h(PhDownloadSimple)),
  },
  {
    label: t('favorite.exportCbz'),
    key: 'export-cbz',
    icon: () => h(NIcon, { size: 18 }, () => h(PhFileZip)),
  },
]

async function handleAction(key: string) {
  if (key === 'download') {
    await downloadSelected()
  } else if (key === 'export-pdf' && !busy.value) {
    const names = metadata()
    const jobs = [...selectedIds.value].map(id => enqueuePdf({ id, name: names[id]?.name || 'JM' + id }))
    if (!jobs.length) return
    message.info(t('exportProgress.pdfQueued'))
    selectedIds.value.clear()
    const results = await Promise.all(jobs)
    const failed = results.filter(result => result.status === 'error').length
    if (failed) message.warning(t('mobile.pdfFailed', { count: failed }))
    else message.success(t('mobile.pdfExported', { count: jobs.length }))
  } else if (key === 'export-cbz') {
    await exportCbz()
  }
}

/// 下载选中的漫画：逐本调用原来的「一键下载漫画」命令，行为与源码一致
async function downloadSelected() {
  if (selectedIds.value.size === 0 || busy.value) {
    return
  }

  const comicIds = [...selectedIds.value]
  busy.value = true

  let created = 0
  let alreadyDownloaded = 0
  let failed = 0

  for (const comicId of comicIds) {
    const result = await commands.downloadComic(comicId)
    if (result.status === 'ok') {
      created += 1
    } else if (result.error.code === 'already-downloaded') {
      alreadyDownloaded += 1
    } else {
      failed += 1
      console.error(result.error)
    }
  }

  busy.value = false

  const parts = [t('favorite.createdTasks', { created })]
  if (alreadyDownloaded > 0) {
    parts.push(t('favorite.allDownloaded', { count: alreadyDownloaded }))
  }
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
  }
  message.success(parts.join('，'), { duration: 8000 })
}

async function exportCbz() {
  if (selectedIds.value.size === 0 || busy.value) {
    return
  }

  const comicIds = [...selectedIds.value]
  busy.value = true
  const result = await commands.exportCbzWithoutDownload(comicIds)
  busy.value = false

  if (result.status === 'error') {
    console.error(result.error)
    showError(result.error)
    return
  }

  message.success(t('favorite.exportedMsg', { count: comicIds.length }), { duration: 8000 })
}
const {
  groups,
  findFavoriteGroup,
  createFavoriteGroup,
  addComicsToGroup,
  removeComicsFromGroup,
  renameFavoriteGroup,
  deleteFavoriteGroup,
} = useFavoriteGroups()
const localFolder = ref<string>()
const localGroup = computed(() => (localFolder.value ? findFavoriteGroup(localFolder.value) : undefined))
const temporary = ref<ComicInFavorite[]>([])
const localQuery = ref('')
const localItems = computed(() => {
  const group = localGroup.value
  const items = group
    ? group.comicIds.map((id) => ({
        id,
        name: group.meta[id]?.name || 'JM' + id,
        author: group.meta[id]?.author || '',
      }))
    : temporary.value
  const term = localQuery.value.trim().toLowerCase()
  return term
    ? items.filter((item) =>
        [item.name, item.author, String(item.id)].some((part) => part.toLowerCase().includes(term)),
      )
    : items
})
const picking = ref(false)
const groupMenu = computed(() => [
  { key: 'temp', label: t('favoriteButton.tempFolder') },
  ...groups.value.map((g) => ({ key: g.id, label: g.name + ' · ' + g.comicIds.length })),
  { key: 'new', label: '＋ ' + t('favorite.groups.create') },
])
const addMenu = computed(() => groupMenu.value.filter((item) => item.key !== 'temp' && item.key !== localFolder.value))
const savedMeta = new Map<number, FavoriteGroupMeta>()
function metadata() {
  const known = new Map(savedMeta)
  for (const item of [...displayedComics.value, ...localItems.value]) {
    known.set(item.id, { name: item.name, author: item.author })
  }
  return Object.fromEntries([...known].filter(([id]) => selectedIds.value.has(id)))
}
function editGroup(rename = false, useSelection = false) {
  const group = localGroup.value
  const name = ref(rename ? (group?.name ?? '') : '')
  dialog.create({
    title: t(rename ? 'favorite.groups.rename' : 'favorite.groups.create'),
    content: () =>
      h(NInput, {
        value: name.value,
        placeholder: t('favorite.groups.namePlaceholder'),
        maxlength: 60,
        'onUpdate:value': (v: string) => {
          name.value = v
        },
      }),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      if (!name.value.trim()) {
        message.warning(t('favorite.groups.nameEmpty'))
        return false
      }
      if (rename && group) return renameFavoriteGroup(group.id, name.value)
      const created = createFavoriteGroup(
        name.value,
        useSelection ? [...selectedIds.value] : [],
        useSelection ? metadata() : {},
      )
      message.success(t('favorite.groups.createSuccess', { name: created.name, count: created.comicIds.length }))
      if (useSelection) endPicking()
      else switchLocal(created.id)
    },
  })
}
function addToGroup(id: string) {
  if (id === 'new') return editGroup(false, true)
  const group = findFavoriteGroup(id)
  if (!group) return
  const { added, skipped } = addComicsToGroup(id, [...selectedIds.value], metadata())
  message.success(t('favorite.groups.addPartial', { name: group.name, added, skipped }))
  endPicking()
}
function deleteGroup() {
  const group = localGroup.value
  if (!group) return
  dialog.warning({
    title: t('favorite.groups.delete'),
    content: t('favorite.groups.deleteConfirm', { name: group.name }),
    positiveText: t('common.confirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      deleteFavoriteGroup(group.id)
      switchLocal(undefined)
    },
  })
}
async function refreshTemporary() {
  try {
    temporary.value = await commands.getTempFavorites()
  } catch (error) {
    message.error(String(error))
  }
}
function endPicking() {
  picking.value = false
  clearSelection()
  savedMeta.clear()
}
function switchLocal(key?: string) {
  if (key === 'new') return editGroup()
  endPicking()
  localQuery.value = ''
  localFolder.value = key
  if (key === 'temp') void refreshTemporary()
}
watch([() => store.currentTabName, () => store.tempFavoritesRevision], ([tab]) => {
  if (tab === 'favorite' && localFolder.value === 'temp') void refreshTemporary()
})
watch(
  () => store.userProfile,
  () => switchLocal(undefined),
)
function selectVisible() {
  picking.value = true
  const items = localFolder.value ? localItems.value : displayedComics.value
  for (const item of items) {
    selectedIds.value.add(item.id)
    savedMeta.set(item.id, { name: item.name, author: item.author })
  }
}
function choose(comic: Pick<ComicInFavorite, 'id' | 'author' | 'name'>, multi: boolean) {
  if (!multi) endPicking()
  picking.value = true
  toggleSelect(comic.id)
  if (!selectedIds.value.size) return endPicking()
  savedMeta.set(comic.id, { name: comic.name, author: comic.author })
}
function removeFromGroup() {
  if (!localGroup.value) return
  removeComicsFromGroup(localGroup.value.id, [...selectedIds.value])
  endPicking()
}
</script>

<template>
  <div class="h-full flex flex-col gap-2" @keydown.esc="endPicking" @click.self="endPicking">
    <div class="fav-tools">
      <template v-if="picking">
        <b>{{ t('favorite.selected', { count: selectedCount }) }}</b>
        <n-button size="small" @click="selectVisible">
          {{
            t('mobile.selectPage', {
              count: localFolder ? localItems.length : displayedComics.length,
            })
          }}
        </n-button>
        <n-dropdown trigger="click" :options="addMenu" @select="addToGroup">
          <n-button size="small" :disabled="!selectedCount">{{ t('favorite.groups.addTo') }}</n-button>
        </n-dropdown>
        <n-button v-if="localGroup" size="small" :disabled="!selectedCount" @click="removeFromGroup">
          {{ t('favorite.groups.removeSelected') }}
        </n-button>
        <n-dropdown trigger="click" :options="actionOptions" @select="handleAction">
          <n-button size="small" type="primary" :disabled="!selectedCount" :loading="busy">
            {{ t('favorite.downloadExport', { count: selectedCount }) }}
          </n-button>
        </n-dropdown>
        <n-button class="ml-auto" size="small" quaternary @click="endPicking">{{ t('common.cancel') }}</n-button>
      </template>
      <template v-else>
        <template v-if="!localFolder && store.getFavoriteResult">
          <n-select
            v-model:value="folderIdSelected"
            class="w-28 shrink-0"
            :options="folderOptions"
            :show-checkmark="false"
            size="small"
            @update-value="changeFilter($event, sortSelected)" />
          <n-select
            v-model:value="sortSelected"
            class="w-24 shrink-0"
            :options="sortOptions"
            :show-checkmark="false"
            size="small"
            @update-value="changeFilter(folderIdSelected, $event)" />
        </template>
        <n-button v-if="localFolder" size="small" quaternary @click="switchLocal()">
          ← {{ t('favorite.groups.back') }}
        </n-button>
        <n-dropdown trigger="click" :options="groupMenu" @select="switchLocal">
          <button class="group-menu">
            {{
              localGroup?.name ??
              (localFolder ? t('favoriteButton.tempFolder') : t('favorite.groups.toggle', { count: groups.length }))
            }}
            ▾
          </button>
        </n-dropdown>
        <n-dropdown
          v-if="localGroup"
          trigger="click"
          :options="[
            { key: 'edit', label: t('favorite.groups.rename') },
            { key: 'delete', label: t('favorite.groups.delete') },
          ]"
          @select="(key: string) => (key === 'edit' ? editGroup(true) : deleteGroup())">
          <n-button size="small" quaternary>•••</n-button>
        </n-dropdown>
        <n-input
          v-if="localFolder"
          v-model:value="localQuery"
          clearable
          size="small"
          class="flex-1"
          :placeholder="t('search.keywordLabel')" />
      </template>
    </div>
    <div v-if="localFolder" class="overflow-auto px-2 comic-grid" @click.self="endPicking">
      <div v-if="!localItems.length" class="py-10 text-center text-gray-5 col-span-full">
        {{ t(localGroup ? 'favorite.groups.empty' : 'favorite.emptyFolder') }}
      </div>
      <ComicCard
        hide-bookmark
        v-for="item in localItems"
        :key="item.id"
        :comic-id="item.id"
        :comic-title="item.name"
        :comic-author="item.author"
        :comic-downloaded="false"
        comic-download-dir=""
        selectable
        :selected="selectedIds.has(item.id)"
        :picking="picking"
        @select="choose(item, $event)"
        @page="selectVisible"
        @favorite-changed="refreshTemporary" />
    </div>
    <div v-else-if="!store.userProfile" class="text-center py-10 text-gray-5">{{ t('favoriteButton.needLogin') }}</div>
    <template v-else>
      <div
        v-show="!picking"
        v-if="store.getFavoriteResult !== undefined"
        class="flex items-center gap-2 box-border px-2 pt-2">
        <n-input
          v-model:value="keyword"
          class="flex-1 min-w-30"
          size="small"
          clearable
          :loading="indexBuilding"
          :placeholder="indexBuilding ? t('favorite.index.building') : t('favorite.index.searchPlaceholder')"
          @focus="onSearchFocus">
          <template #prefix>
            <n-icon size="16">
              <PhMagnifyingGlass />
            </n-icon>
          </template>
        </n-input>
        <n-button
          class="shrink-0"
          size="small"
          type="primary"
          secondary
          :title="t('favorite.syncFavorite')"
          :loading="syncing"
          @click="syncFavoriteFolder">
          <template #icon>
            <n-icon size="18">
              <PhArrowClockwise />
            </n-icon>
          </template>
        </n-button>
        <div class="flex items-center gap-1 text-xs text-gray-500 cursor-pointer select-none" @click="toggleTagsDrawer">
          <n-icon size="14">
            <PhTag />
          </n-icon>
          <span>{{ t('favorite.tags.header', { count: filteredFavoriteTags.length }) }}</span>
          <span v-if="appliedTags.length > 0" class="text-orange">
            {{ t('favorite.tags.applied', { count: appliedTags.length }) }}
          </span>
          <span class="text-gray-4">{{ tagsExpanded ? t('common.collapse') : t('common.expand') }}</span>
        </div>
      </div>
      <div v-if="tagChecking || appliedTags.length" class="flex flex-wrap items-center gap-1 px-2">
        <n-button v-for="tag in appliedTags" :key="tag" size="tiny" secondary type="primary" @click="toggleTag(tag)">
          {{ tag }} ×
        </n-button>
        <span v-if="tagChecking" class="flex items-center gap-1 text-xs text-gray-500">
          <loading-spinner :size="10" />
          {{ tagProgressText }}
          <n-button size="tiny" @click="cancelTagCheck">{{ t('favorite.tags.cancelFetch') }}</n-button>
        </span>
        <template v-else-if="appliedTags.length > 0">
          <span class="text-xs text-gray-500">{{ tagProgressText }}</span>
          <n-button v-if="tagCheckQueue.length > 0" size="tiny" @click="continueTagCheck">
            {{ t('favorite.tags.checkMore') }}
          </n-button>
        </template>
        <span v-if="!tagChecking && tagCheckFailed > 0" class="text-xs text-orange">
          {{ t('favorite.tags.fetchFailed', { count: tagCheckFailed }) }}
        </span>
      </div>

      <!-- 抽屉内容：标签按出现次数倒序，显示计数，可单选可多选 -->
      <div
        v-if="store.getFavoriteResult !== undefined && tagsExpanded"
        class="flex flex-col gap-1 box-border px-2 max-h-50 overflow-auto shrink-0">
        <div v-if="favoritesIndex === null" class="flex items-center gap-2 text-xs text-gray-500">
          <span>{{ t('favorite.tags.noIndex') }}</span>
          <n-button size="tiny" @click="onSearchFocus">{{ t('favorite.tags.buildIndex') }}</n-button>
        </div>
        <template v-else>
          <div v-if="filteredFavoriteTags.length === 0" class="text-xs text-gray-500">
            {{ t('favorite.tags.empty') }}
          </div>
          <div v-else class="flex flex-wrap items-center gap-1">
            <n-button
              v-for="tag in visibleFavoriteTags"
              :key="tag.name"
              size="tiny"
              secondary
              :type="tagSelection.has(tag.name) ? 'primary' : 'default'"
              @click="toggleTag(tag.name)">
              {{ tag.name }}
              <span class="ml-1 text-[10px] opacity-60">{{ tag.count }}</span>
            </n-button>
            <span
              v-if="hasMoreFavoriteTags"
              class="text-xs text-gray-4 cursor-pointer select-none hover:text-gray-6"
              @click="loadMoreFavoriteTags">
              {{ tagExpandLabel(t, remainingFavoriteTags) }}
            </span>
            <span
              v-if="canCollapseFavoriteTags"
              class="text-xs text-gray-4 cursor-pointer select-none hover:text-gray-6"
              @click="collapseFavoriteTags">
              {{ t('common.collapse') }}
            </span>
          </div>

          <div class="flex items-center gap-2 flex-wrap">
            <n-button
              size="tiny"
              :disabled="tagSelection.size === 0 && appliedTags.length === 0"
              @click="clearTagFilter">
              {{ t('favorite.tags.clear') }}
            </n-button>
            <n-button
              v-if="tagCheckQueue.length > 0 && appliedTags.length === 0"
              size="tiny"
              :loading="tagChecking"
              @click="continueTagCheck">
              {{ t('favorite.tags.fetchButton', { count: tagCheckQueue.length }) }}
            </n-button>
            <span class="text-xs text-gray-400">
              {{ t('favorite.tags.cachedCount', { cached: tagCached, total: tagTotal }) }}
            </span>
          </div>
        </template>
      </div>

      <div v-if="loading" class="flex flex-col items-center gap-3 py-16 text-orange">
        <loading-spinner :size="14" />
        <span class="text-sm text-gray-500">{{ t('favorite.loadingFolder') }}</span>
      </div>

      <div
        ref="listRef"
        v-if="!loading && store.getFavoriteResult !== undefined"
        class="overflow-auto box-border px-2 comic-grid"
        @click.self="endPicking">
        <ComicCard
          hide-bookmark
          v-for="comicInFavorite in displayedComics"
          :key="comicInFavorite.id"
          selectable
          :picking="picking"
          :selected="selectedIds.has(comicInFavorite.id)"
          @select="choose(comicInFavorite, $event)"
          @page="selectVisible"
          :comic-id="comicInFavorite.id"
          :comic-title="comicInFavorite.name"
          :comic-author="comicInFavorite.author"
          :comic-downloaded="comicInFavorite.isDownloaded"
          :comic-download-dir="comicInFavorite.comicDownloadDir"
          :is-favorite="true"
          @favorite-changed="refreshFavourite()" />
      </div>

      <div class="flex items-center justify-center gap-3 box-border p-2 pt-0 mt-auto">
        <!-- 搜索时列表换成索引结果：条数跟着结果走，分页先收起来 -->
        <span class="text-xs text-gray-500">
          {{
            filteredIndexComics === undefined
              ? t('favorite.totalCount', { count: store.getFavoriteResult?.total ?? 0 })
              : t('favorite.index.hitCount', { count: filteredIndexComics.length })
          }}
        </span>
        <n-pagination
          v-if="filteredIndexComics === undefined"
          :page-count="favoritePageCount"
          :page="pageSelected"
          @update:page="changePage($event)" />
      </div>
    </template>
  </div>
</template>
<style scoped>
.fav-tools {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  padding: 8px 8px 0;
}
.group-menu {
  cursor: pointer;
  background: none;
  border: none;
  font-size: 16px;
  font-weight: 600;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 240px;
}
</style>
