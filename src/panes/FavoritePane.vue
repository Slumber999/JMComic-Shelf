<script setup lang="ts">
import { removeTemporaryWithUndo, useUndoMessage } from '../useUndoMessage.ts'
import { useOfficialTagSets } from './favorite/useOfficialTagSets.ts'
import { useFavoriteTransfers } from './favorite/useFavoriteTransfers.ts'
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
import ComicBatchBar from '../components/ComicBatchBar.vue'
import ComicCard from '../components/ComicCard.vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { useStore } from '../store.ts'
import { useFavoriteRequests } from '../favoriteFolders.ts'
import { PhArrowClockwise, PhMagnifyingGlass, PhTag } from '@phosphor-icons/vue'
import { useI18n } from '../i18n.ts'
import { tagExpandLabel, useTagCloudPaging } from '../tagCloudPaging.ts'
import { hideRareTags, RARE_TAG_MIN_COUNT } from '../hideRareTags.ts'

const showUndo = useUndoMessage()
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
// 临时收藏夹只读本地数据，保留上次的官方文件夹编号供返回时使用。
const TEMP_FOLDER = 'temp'
const inTemporary = ref(false)
const favoriteRequest = useFavoriteRequests(() => folderIdSelected.value)
const listRef = ref<HTMLElement>()

// 多选：选中集合与分页无关，跨页保留
const selectedIds = ref<Set<number>>(new Set())
const selectedCount = computed(() => selectedIds.value.size)

const busy = ref<boolean>(false)
const loading = ref(false)
const loadFailed = ref(false)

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
const { clearOfficialTagSets, isExcludedByOfficial, resolveOfficialTagSets } =
  useOfficialTagSets(tagCheckCancelled)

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
  { label: t('favoriteButton.tempFolder'), value: TEMP_FOLDER },
])

function selectFolder(value: number | typeof TEMP_FOLDER) {
  switchGroup()
  inTemporary.value = value === TEMP_FOLDER
  if (value !== TEMP_FOLDER && store.userProfile) void changeFilter(value, sortSelected.value)
}

async function getFavourite(folderId: number, page: number, sort: FavoriteSort) {
  if (store.userProfile === undefined) {
    return
  }
  folderIdSelected.value = folderId
  sortSelected.value = sort
  pageSelected.value = page
  const current = favoriteRequest('list')
  loading.value = true
  loadFailed.value = false
  // 一页 40 条 = 服务端两页（每页约 20 条）：两页并发发出，再按页序拼起来
  const firstServerPage = (page - 1) * SERVER_PAGES_PER_PAGE + 1
  let results
  try {
    results = await Promise.all(
      Array.from({ length: SERVER_PAGES_PER_PAGE }, (_, index) =>
        commands.getFavoriteFolder(folderId, firstServerPage + index, sort),
      ),
    )
  } catch (error) {
    if (current()) {
      loadFailed.value = true
      message.error(String(error))
    }
    return false
  } finally {
    if (current()) loading.value = false
  }
  if (!current()) return false
  const pages: GetFavoriteResult[] = []
  for (const result of results) {
    if (result.status === 'error') {
      loadFailed.value = true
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
  return true
}

/// 换页/换筛选：取完数据后把列表滚回顶部
async function changePage(page: number) {
  if (!(await getFavourite(folderIdSelected.value, page, sortSelected.value))) return
  await nextTick()
  scrollListToTop(listRef.value)
}

/// 换收藏夹/排序：索引缓存、关键词和标签一起作废，再读一次新收藏夹的
async function changeFilter(folderId: number, sort: FavoriteSort) {
  endPicking()
  clearIndexSearch()
  if (!(await getFavourite(folderId, 1, sort))) return false
  const current = favoriteRequest()
  await loadFavoritesIndex()
  if (!current()) return false
  if (favoritesIndex.value !== null) {
    await loadFavoriteTags()
  }
  await nextTick()
  if (!current()) return false
  scrollListToTop(listRef.value)
  return true
}

/// 收藏状态变化后刷新：保持当前收藏夹、排序与页码，别把用户踢回第一页
async function refreshFavourite() {
  if (!(await getFavourite(folderIdSelected.value, pageSelected.value, sortSelected.value))) return

  // 本页最后一条被取消收藏时页码会越界，退回最后一页
  if (favoritePageCount.value > 0 && pageSelected.value > favoritePageCount.value) {
    if (!(await getFavourite(folderIdSelected.value, favoritePageCount.value, sortSelected.value))) return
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
    // 直接重新读取服务端列表，刷新不应改变账号的收藏状态。
    if (!(await changeFilter(0, 'FavoriteTime'))) return
    const syncedFolder = favoriteRequest()
    message.success(t('favorite.synced'))

    if (!indexExisted) {
      return
    }
    const indexResult = await commands.updateFavoritesIndex(folderId)
    if (!syncedFolder()) return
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
  const current = favoriteRequest('index')
  const index = await commands.getFavoritesIndex(folderIdSelected.value)
  if (current()) favoritesIndex.value = index
}

async function retryFavoritePage() {
  if (!(await getFavourite(folderIdSelected.value, pageSelected.value, sortSelected.value))) return
  await loadFavoritesIndex()
  if (favoritesIndex.value) await loadFavoriteTags()
}

/// 读标签快照：纯本地读缓存文件，不发请求
async function loadFavoriteTags() {
  const current = favoriteRequest('tags')
  const snapshot = await commands.getFavoritesTags(folderIdSelected.value)
  if (!current()) return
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
  clearOfficialTagSets()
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
  const current = favoriteRequest()
  tagChecking.value = true
  try {
    let budget = TAG_CHECK_BUDGET
    while (!tagCheckCancelled.value && budget > 0) {
      const ids = tagCheckQueue.value.slice(0, Math.min(TAG_CHECK_CHUNK, budget)).map((comic) => comic.id)
      if (ids.length === 0) {
        break
      }
      const result = await commands.fetchComicTags(ids, ids.length)
      if (!current()) return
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
  const current = favoriteRequest()
  if (indexBuilding.value) {
    return
  }
  if (favoritesIndex.value === null) {
    // 配置页可能刚建过，先读一次本地文件再决定要不要提示
    await loadFavoritesIndex()
    if (!current()) return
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
    onPositiveClick: () => {
      if (current()) void buildFavoritesIndex()
    },
    onNegativeClick: () => indexPromptDismissed.add(folderIdSelected.value),
  })
}

/// 全量建立索引：过程里搜索框转圈，结果用 message 报
async function buildFavoritesIndex() {
  const current = favoriteRequest()
  indexBuilding.value = true
  try {
    const result = await commands.buildFavoritesIndex(folderIdSelected.value)
    if (!current()) return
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

const { handleAction } = useFavoriteTransfers(selectedIds, busy, metadata)

const {
  groups,
  findFavoriteGroup,
  createFavoriteGroup,
  addComicsToGroup,
  removeMembersWithUndo,
  renameFavoriteGroup,
  removeGroupWithUndo,
} = useFavoriteGroups()
const groupId = ref<string>()
const localGroup = computed(() => groupId.value ? findFavoriteGroup(groupId.value) : undefined)
const localFolder = computed(() => !!localGroup.value || inTemporary.value)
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
const picking = computed(() => selectedCount.value > 0)
const groupMenu = computed(() => [
  ...groups.value.map((g) => ({ key: g.id, label: g.name + ' · ' + g.comicIds.length })),
  { key: 'new', label: '＋ ' + t('favorite.groups.create') },
])
const addMenu = computed(() => groupMenu.value.filter((item) => item.key !== groupId.value))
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
      else switchGroup(created.id)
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
      const undo = removeGroupWithUndo(group.id)
      if (undo) showUndo(t('favorite.groups.deleted', { name: group.name }), undo)
      switchGroup()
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
  selectedIds.value.clear()
  savedMeta.clear()
}
watch([keyword, localQuery, appliedTags], endPicking)
watch(picking, active => {
  if (!active) savedMeta.clear()
})
function switchGroup(key?: string) {
  if (key === 'new') return editGroup()
  endPicking()
  localQuery.value = ''
  groupId.value = key
}
watch(
  [() => store.currentTabName, () => store.tempFavoritesRevision, inTemporary, groupId],
  ([tab]) => {
    if (tab === 'favorite' && inTemporary.value && !groupId.value) void refreshTemporary()
  },
  { immediate: true },
)
watch(
  () => store.userProfile?.uid,
  (uid) => {
    store.getFavoriteResult = undefined
    switchGroup()
    inTemporary.value = !uid
    folderIdSelected.value = 0
    tagsExpanded.value = loading.value = loadFailed.value = false
    indexPromptDismissed.clear()
    if (uid) void changeFilter(0, 'FavoriteTime')
    else clearIndexSearch()
  },
  { immediate: true, flush: 'sync' },
)
function selectVisible() {
  const items = localFolder.value ? localItems.value : displayedComics.value
  for (const item of items) {
    selectedIds.value.add(item.id)
    savedMeta.set(item.id, { name: item.name, author: item.author })
  }
}
function choose(comic: Pick<ComicInFavorite, 'id' | 'author' | 'name'>, multi: boolean) {
  if (!multi) endPicking()
  toggleSelect(comic.id)
  if (!selectedIds.value.size) return endPicking()
  savedMeta.set(comic.id, { name: comic.name, author: comic.author })
}
async function removeFromTemporary() {
  if (busy.value || !selectedIds.value.size) return
  busy.value = true
  try {
    const {count,undo} = await removeTemporaryWithUndo([...selectedIds.value])
    if (inTemporary.value && !localGroup.value) endPicking()
    if (count) showUndo(t('favorite.unfavorited', {count}), undo)
  } catch (error) {
    console.error(error)
    message.error(t('favorite.failedCount', { count: selectedIds.value.size }))
  } finally {
    busy.value = false
  }
}
function removeFromGroup() {
  if (!localGroup.value) return
  const count = selectedIds.value.size
  const undo = removeMembersWithUndo(localGroup.value.id, [...selectedIds.value])
  if (undo) showUndo(t('favorite.groups.removeDone', { count }), undo)
  endPicking()
}
defineExpose({
  back() {
    if (picking.value) endPicking()
    else if (localGroup.value) switchGroup()
    else if (inTemporary.value && store.userProfile) inTemporary.value = false
    else return false
    return true
  },
})
</script>

<template>
  <div class="relative h-full flex flex-col gap-2" @click.self="endPicking">
    <div class="fav-tools">
      <template v-if="!localGroup">
        <n-select
          :value="inTemporary ? TEMP_FOLDER : folderIdSelected"
          class="w-32 shrink-0"
          :options="folderOptions"
          :show-checkmark="false"
          size="small"
          @update-value="selectFolder" />
        <n-select
          v-if="!inTemporary && store.getFavoriteResult"
          v-model:value="sortSelected"
          class="w-24 shrink-0"
          :options="sortOptions"
          :show-checkmark="false"
          size="small"
          @update-value="changeFilter(folderIdSelected, $event)" />
      </template>
      <n-button v-if="localGroup" size="small" quaternary @click="switchGroup()">
        ← {{ t('mobile.back') }}
      </n-button>
      <n-dropdown trigger="click" :options="groupMenu" @select="switchGroup">
        <button class="group-menu">
          {{ localGroup?.name ?? t('favorite.groups.toggle', { count: groups.length }) }}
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
    </div>
    <ComicBatchBar
      v-if="picking"
      :count="selectedCount"
      :disabled="busy"
      @clear="endPicking"
      @page="selectVisible"
      @cbz="handleAction('export-cbz')"
      @pdf="handleAction('export-pdf')">
      <template #before>
        <n-dropdown trigger="click" :options="addMenu" @select="addToGroup">
          <n-button size="small" :disabled="busy">{{ t('favorite.groups.addTo') }}</n-button>
        </n-dropdown>
        <n-button size="small" type="primary" :disabled="busy" @click="handleAction('download')">
          {{ t('common.download') }}
        </n-button>
      </template>
      <n-button v-if="localGroup" size="small" type="error" secondary :disabled="busy" @click="removeFromGroup">
        {{ t('favorite.groups.removeSelected') }}
      </n-button>
      <n-button v-else-if="inTemporary" size="small" type="error" secondary :disabled="busy" @click="removeFromTemporary">
        {{ t('favorite.unfavorite') }}
      </n-button>
    </ComicBatchBar>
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
      <div v-else-if="loadFailed" class="text-center py-10">
        <n-button size="small" @click="retryFavoritePage">{{ t('common.retry') }}</n-button>
      </div>

      <div
        ref="listRef"
        v-if="!loading && !loadFailed && store.getFavoriteResult !== undefined"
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
.comic-grid {
  padding-bottom: var(--batch-space, 0px);
}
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
