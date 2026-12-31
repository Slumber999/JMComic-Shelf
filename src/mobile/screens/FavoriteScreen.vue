<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { PhMagnifyingGlass } from '@phosphor-icons/vue'
import { NSelect, useDialog, useMessage } from 'naive-ui'
import { commands } from '../../bindings.ts'
import type {
  ComicInFavorite,
  GetFavoriteResult,
} from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { useFavoriteIndex } from '../favorite/useFavoriteIndex.ts'
import { useFavoriteRequests } from '../../favoriteFolders.ts'
import { coverThumbUrl } from '../../reader/protocol.ts'
import { tagExpandLabel, useTagCloudPaging } from '../../tagCloudPaging.ts'
import { hideRareTags, RARE_TAG_MIN_COUNT } from '../../hideRareTags.ts'
import ComicGrid from '../components/ComicGrid.vue'
import ComicGridCard from '../components/ComicGridCard.vue'
import FavoriteFilterDrawer, { type FavoriteFilter } from '../components/FavoriteFilterDrawer.vue'
import FavoriteGroupCard from '../components/FavoriteGroupCard.vue'
import FavoriteBatchSheets from '../components/FavoriteBatchSheets.vue'
import ListStatus from '../components/ListStatus.vue'
import MobilePager from '../components/MobilePager.vue'
import PullRefreshBar from '../components/PullRefreshBar.vue'
import SelectionBar from '../components/SelectionBar.vue'
import TagChips from '../components/TagChips.vue'
import { clearListCache, readListCache, writeListCache } from '../listCache.ts'
import { clearListMemory, readListMemory, useListMemory } from '../listMemory.ts'
import { LIST_PAGE_SIZE, pageCountOf, slicePage } from '../paging.ts'
import { usePullRefresh } from '../usePullRefresh.ts'
import { useScreenScroll } from '../useScrollHost.ts'
import { retryResult } from '../netRetry.ts'
import { registerSelection } from '../selectionMode.ts'
import { useSelection } from '../useSelection.ts'
import { useGroupView } from '../favorite/useGroupView.ts'
import { usePageLayer } from '../useNavStack.ts'
import { removeTemporaryWithUndo, useUndoMessage } from '../../useUndoMessage.ts'
import type { DetailTarget, MobileScreen } from '../useNavStack.ts'

/// 收藏夹服务端每页约 20 条（与桌面一致：一次并取两页 = 40 条）
const SERVER_PAGES_PER_PAGE = 2
const MEMORY_KEY = 'favorite'
/// 临时收藏夹的伪文件夹 id（纯本地）
const TEMP_FOLDER_ID = -1

const { t } = useI18n()
const store = useStore()
const { scrollToTop } = useScreenScroll()
const { save, restore } = useListMemory(MEMORY_KEY)
const dialog = useDialog()
const message = useMessage()
const showUndo = useUndoMessage()
const emit = defineEmits<{ navigate: [screen: MobileScreen, detail?: DetailTarget]; login: [] }>()

interface FolderOption {
  id: number
  label: string
}

/// 列表数据缓存：同一收藏夹 + 同一筛选条件回来时直接用
interface FavoriteCache {
  context: string
  page: number
  comics: ComicInFavorite[]
  total: number
  serverPageSize: number
  folders: FolderOption[]
  folderCounts: Map<number, number>
}

/// 位置记忆 / 数据缓存共用的上下文：收藏夹 + 搜索词 + 标签
function memoryContext(): string {
  return JSON.stringify({
    uid: store.userProfile?.uid,
    folderId: folderId.value,
    tags: selectedTags.value,
    search: activeKeyword.value,
  })
}

const folders = ref<FolderOption[]>([])
/// 文件夹下拉里的本数：后端口径和列表一致，打开下拉时分文件夹取一次
const folderCounts = ref<Map<number, number>>(new Map())
const folderCountsLoading = ref(false)
const folderId = ref(0)
const favoriteRequest = useFavoriteRequests(() => folderId.value)
const comics = ref<ComicInFavorite[]>([])
const total = ref(0)
/// 服务端每页条数：只用来估算建立索引要扫几页
const serverPageSize = ref(0)
const page = ref(1)
const loading = ref(false)
const failed = ref(false)
const transfers = ref<InstanceType<typeof FavoriteBatchSheets>>()
const removing = ref(false)
const removalDone = ref(0)
const removalTotal = ref(0)

const selection = useSelection()
const { selecting, selectedIds, selectedCount, isSelected, enter, toggle, clearSelection, selectPage, exit } = selection
const busy = computed(() => removing.value || !!transfers.value?.busy)

/// 分组抽屉只在「全部」收藏夹显示；展开状态只在本会话里，每次进来默认收起
const showGroupDrawer = computed(() => folderId.value === 0)
const activeFilter = ref<FavoriteFilter | null>(null)
const tagsExpanded = computed(() => activeFilter.value === 'tags')
const visibleFilter = computed(() => (showGroupDrawer.value || tagsExpanded.value ? activeFilter.value : null))

// 分组视图压在收藏夹这一屏里：返回键先收起分组，再走原来的屏幕返回
usePageLayer(computed(() => !!visibleFilter.value), () => { activeFilter.value = null })
const {
  groups, activeGroup, groupComics, groupViewOpen, openGroup, closeGroupView,
  renameActiveGroup, deleteActiveGroup, openAddToGroup, removeSelectedFromGroup,
} = useGroupView({
  selection, busy, orderedSelection, groupMetaFor, scrollToTop,
  showGroups: () => { activeFilter.value = 'groups' },
})

onMounted(() => registerSelection('favorite', { active: () => selecting.value, exit }))
onBeforeUnmount(() => registerSelection('favorite'))

const {
  tagIndex, favoriteTags, comicTags, tagIndexComics, tagTotal, tagCached, tagUnknownCount,
  indexBuilding, indexRefreshing, indexRefreshDone, indexRefreshTotal, tagFetching, tagCheckFailed,
  loadFavoritesIndex, loadFavoriteTags, refreshTagData, autoRefreshIndex, promptBuildIndex,
  requestTagFetch, cancelTagFetch, resetAccountIndex,
} = useFavoriteIndex({ folderId, total, serverPageSize, favoriteRequest })

const selectedTags = ref<string[]>([])
/// 搜索框：keyword 是输入中的文字，activeKeyword 是回车生效的搜索词
const keyword = ref('')
const activeKeyword = ref('')
/// 连点收藏夹/翻页时只认最后一次请求
let requestId = 0

/// 设置里可隐藏冷门标签：只影响标签筛选抽屉的展示
const filteredFavoriteTags = computed(() =>
  hideRareTags.value
    ? favoriteTags.value.filter((tag) => tag.count >= RARE_TAG_MIN_COUNT)
    : favoriteTags.value,
)
/// 标签云分批显示：初始 30 个，每次「展开更多」+50（和桌面 tagCloudPaging 一致）
const {
  visible: visibleFavoriteTags,
  remaining: remainingFavoriteTags,
  hasMore: hasMoreFavoriteTags,
  canCollapse: canCollapseFavoriteTags,
  loadMore: loadMoreFavoriteTags,
  collapse: collapseFavoriteTags,
} = useTagCloudPaging(filteredFavoriteTags)

const tagFilterActive = computed(() => selectedTags.value.length > 0)
const searchActive = computed(() => activeKeyword.value.trim() !== '')
const filterActive = computed(() => searchActive.value || tagFilterActive.value)

/// 搜索按桌面收藏索引过滤：标题 / 作者 / 禁漫号；标签多选 = 同时包含（AND）
const filteredIndexComics = computed(() => {
  const query = activeKeyword.value.trim().toLowerCase()
  return tagIndexComics.value.filter((comic) => {
    if (
      query !== '' &&
      !comic.name.toLowerCase().includes(query) &&
      !comic.author.toLowerCase().includes(query) &&
      !String(comic.id).includes(query)
    ) {
      return false
    }
    if (!tagFilterActive.value) {
      return true
    }
    const own = comicTags.value.get(comic.id)
    return own !== undefined && selectedTags.value.every((tag) => own.includes(tag))
  })
})

/// 没筛选时是服务端那一页；筛选时换成索引结果，页码在本地切
const displayedComics = computed(() => {
  if (!filterActive.value) {
    return comics.value
  }
  return slicePage(filteredIndexComics.value, page.value, LIST_PAGE_SIZE)
})

const selectionPage = computed(() => groupViewOpen.value ? groupComics.value : displayedComics.value)

const serverPageCount = computed(() =>
  total.value <= 0 ? 1 : Math.ceil(total.value / LIST_PAGE_SIZE),
)
const pageCount = computed(() =>
  filterActive.value
    ? pageCountOf(filteredIndexComics.value.length, LIST_PAGE_SIZE)
    : serverPageCount.value,
)
const emptyText = computed(() => {
  if (searchActive.value) {
    return t('search.nothingFound')
  }
  return filterActive.value ? t('mobile.filterEmpty') : t('favorite.emptyFolder')
})

/// 文件夹下拉选项：有计数就带在本数后面，没算出来时只显示名字
const folderOptions = computed(() => {
  const options = folders.value.map((folder) => {
    const count = folderCounts.value.get(folder.id)
    return {
      label: count === undefined ? folder.label : `${folder.label} (${count})`,
      value: folder.id,
    }
  })
  const tempCount = folderCounts.value.get(TEMP_FOLDER_ID)
  options.push({
    label:
      tempCount === undefined
        ? t('favoriteButton.tempFolder')
        : `${t('favoriteButton.tempFolder')} (${tempCount})`,
    value: TEMP_FOLDER_ID,
  })
  return options
})

const busyText = computed(() => removing.value
  ? t('mobile.batchProgress', {
      action: t('favorite.unfavorite'), done: removalDone.value, total: removalTotal.value,
    })
  : transfers.value?.busyText ?? '',
)

const tagProgressText = computed(() => {
  if (!tagFilterActive.value) {
    return t('favorite.tags.cachedCount', { cached: tagCached.value, total: tagTotal.value })
  }
  if (tagUnknownCount.value === 0) {
    return t('favorite.tags.checkDone', {
      total: tagIndexComics.value.length,
      hits: filteredIndexComics.value.length,
    })
  }
  return t('favorite.tags.checkProgress', {
    checked: tagCached.value,
    total: tagIndexComics.value.length,
    hits: filteredIndexComics.value.length,
  })
})

/// 只刷新文件夹列表，不动当前列表（临时收藏夹模式也要能切回官方文件夹）
async function refreshFolderList() {
  if (store.userProfile === undefined) return
  const current = favoriteRequest()
  try {
    const result = await commands.getFavoriteFolder(0, 1, 'FavoriteTime')
    if (!current() || result.status === 'error') return
    folders.value = [
      { id: 0, label: t('favorite.allFolders') },
      ...result.data.folderList.map((folder) => ({ id: Number(folder.FID), label: folder.name })),
    ]
  } catch (error) {
    console.error(error)
  }
}

/// 临时收藏夹：纯本地列表，不依赖登录态
async function loadTempFavorites(nextPage: number) {
  const currentRequest = ++requestId
  loading.value = true
  failed.value = false
  try {
    if (folders.value.length === 0) {
      await refreshFolderList()
    }
    const list = await commands.getTempFavorites()
    if (currentRequest !== requestId || folderId.value !== TEMP_FOLDER_ID) return
    total.value = list.length
    serverPageSize.value = LIST_PAGE_SIZE
    page.value = Math.min(nextPage, pageCountOf(list.length, LIST_PAGE_SIZE))
    comics.value = slicePage(list, page.value, LIST_PAGE_SIZE)
    const next = new Map(folderCounts.value)
    next.set(TEMP_FOLDER_ID, list.length)
    folderCounts.value = next
  } catch (error) {
    console.error(error)
    if (currentRequest === requestId && folderId.value === TEMP_FOLDER_ID) failed.value = true
  } finally {
    if (currentRequest === requestId) loading.value = false
  }
}

watch(() => store.tempFavoritesRevision, () => {
  clearListCache(MEMORY_KEY)
  if (folderId.value === TEMP_FOLDER_ID) void loadTempFavorites(page.value)
  else if (folders.value.length) void loadFolderCounts()
})

async function load(nextPage: number) {
  if (folderId.value === TEMP_FOLDER_ID) {
    await loadTempFavorites(nextPage)
    return
  }
  if (store.userProfile === undefined) {
    return
  }

  const currentRequest = ++requestId
  loading.value = true
  failed.value = false
  const firstServerPage = (nextPage - 1) * SERVER_PAGES_PER_PAGE + 1
  const targetFolder = folderId.value
  // 刷新失败时保留已经拿到的这一页，只弹一条轻提示
  const hadData = comics.value.length > 0

  try {
    const results = await Promise.all(
      Array.from({ length: SERVER_PAGES_PER_PAGE }, (_, index) =>
        retryResult(() => commands.getFavoriteFolder(targetFolder, firstServerPage + index, 'FavoriteTime')),
      ),
    )
    if (currentRequest !== requestId) {
      return
    }

    const pages: GetFavoriteResult[] = []
    for (const result of results) {
      if (result.status === 'error') {
        if (hadData) {
          message.warning(t('mobile.refreshFailedApi', { api: t('tab.favorite') }))
        } else {
          showError(result.error)
          failed.value = true
        }
        return
      }
      pages.push(result.data)
    }

    const firstPage = pages[0]
    if (firstPage === undefined) {
      return
    }
    const seen = new Set<number>()
    comics.value = pages
      .flatMap((data) => data.list)
      .filter((comic) => (seen.has(comic.id) ? false : (seen.add(comic.id), true)))
    total.value = firstPage.total
    serverPageSize.value = firstPage.count
    const nextCounts = new Map(folderCounts.value)
    nextCounts.set(folderId.value, firstPage.total)
    folderCounts.value = nextCounts
    folders.value = [
      { id: 0, label: t('favorite.allFolders') },
      ...firstPage.folderList.map((folder) => ({ id: Number(folder.FID), label: folder.name })),
    ]
    // 首次拿到文件夹列表时把本数补齐，下拉一打开就能看到；已有计数时不重复请求
    if (folders.value.some((folder) => !folderCounts.value.has(folder.id))) {
      void loadFolderCounts()
    }
    page.value = nextPage
  } catch (error) {
    console.error(error)
    if (currentRequest === requestId && !hadData) {
      failed.value = true
    }
  } finally {
    if (currentRequest === requestId) {
      loading.value = false
    }
  }
}

/// 补文件夹本数：每个文件夹取第一页读 total，和列表计数同一口径
async function loadFolderCounts() {
  if (folderCountsLoading.value) {
    return
  }
  folderCountsLoading.value = true
  const profile = store.userProfile
  try {
    if (profile === undefined) {
      const count = (await commands.getTempFavorites()).length
      if (!store.userProfile) folderCounts.value = new Map([[TEMP_FOLDER_ID, count]])
      return
    }
    const results = await Promise.all(
      folders.value.map(async (folder) => {
        const result = await commands.getFavoriteFolder(folder.id, 1, 'FavoriteTime')
        return result.status === 'ok'
          ? ([folder.id, Number(result.data.total)] as const)
          : undefined
      }),
    )
    const count = (await commands.getTempFavorites()).length
    if (store.userProfile?.uid !== profile.uid) return
    const next = new Map(folderCounts.value)
    for (const entry of results) {
      if (entry !== undefined) {
        next.set(entry[0], entry[1])
      }
    }
    next.set(TEMP_FOLDER_ID, count)
    folderCounts.value = next
  } catch (error) {
    console.error(error)
  } finally {
    if (store.userProfile?.uid === profile?.uid) folderCountsLoading.value = false
  }
}

/// 文件夹下拉展开时刷新一次本数
function onFolderDropdownShow(show: boolean) {
  if (show) {
    void loadFolderCounts()
  }
}

/// 点搜索框：索引没建时按桌面流程先说明规模，确认后建立并显示进度
async function onSearchFocus() {
  if (tagIndex.value !== null || indexBuilding.value) {
    return
  }
  const current = favoriteRequest()
  await loadFavoritesIndex()
  if (!current()) return
  if (tagIndex.value === null) {
    promptBuildIndex()
  }
}

/// 回车才生效：搜的是 getFavoritesIndex 拿到的本地索引（标题 / 作者 / 禁漫号）
async function applySearch() {
  const query = keyword.value.trim()
  if (query === '') {
    activeKeyword.value = ''
    page.value = 1
    scrollToTop()
    return
  }
  if (tagIndex.value === null) {
    const current = favoriteRequest()
    await loadFavoritesIndex()
    if (!current()) return
    if (tagIndex.value === null) {
      // 回车是明确动作：即使之前取消过提示，也要再问一次
      promptBuildIndex(true)
      return
    }
  }
  activeKeyword.value = query
  selectedTags.value = []
  page.value = 1
  scrollToTop()
}

function clearSearch() {
  keyword.value = ''
  activeKeyword.value = ''
  page.value = 1
  scrollToTop()
}

async function toggleFilter(filter: FavoriteFilter) {
  activeFilter.value = activeFilter.value === filter ? null : filter
  if (!tagsExpanded.value) return
  if (tagIndex.value === null) {
    await loadFavoritesIndex()
  }
  if (tagIndex.value !== null) {
    await loadFavoriteTags()
  }
}

function toggleTag(tag: string) {
  selectedTags.value = selectedTags.value.includes(tag)
    ? selectedTags.value.filter((item) => item !== tag)
    : [...selectedTags.value, tag]
  page.value = 1
  // 选上标签但缓存还不全：先确认代价，再补一批，进度写在标签条下面
  if (selectedTags.value.length > 0 && tagUnknownCount.value > 0) {
    requestTagFetch()
  }
}

function clearTagFilter() {
  selectedTags.value = []
  page.value = 1
}

function selectFolder(id: number) {
  if (folderId.value === id) {
    return
  }
  exit()
  folderId.value = id
  page.value = 1
  keyword.value = ''
  activeKeyword.value = ''
  selectedTags.value = []
  clearListMemory(MEMORY_KEY)
  clearListCache(MEMORY_KEY)
  scrollToTop()
  // 换文件夹是换一份列表：失败时不要留着上一个文件夹的内容
  comics.value = []
  total.value = 0
  void load(1)
  if (tagsExpanded.value) {
    void refreshTagData()
  }
}

function changePage(next: number) {
  page.value = next
  scrollToTop()
  if (!filterActive.value) {
    void load(next)
  }
}

function onCardSelect(comic: { id: number; name: string }) {
  if (selecting.value) {
    toggle(comic.id)
    return
  }
  emit('navigate', 'detail', { comicId: comic.id, title: comic.name })
}

function onCardLongPress(comic: { id: number }) {
  if (selecting.value) {
    toggle(comic.id)
    return
  }
  enter(comic.id)
}

/// 建组 / 加入时把标题和作者一起存下来，分组视图就不用再拉整个收藏夹
function groupMetaFor(comicIds: number[]): Record<string, { name: string; author: string }> {
  const meta: Record<string, { name: string; author: string }> = {}
  const byId = new Map<number, { name: string; author: string }>()
  for (const comic of comics.value) {
    byId.set(comic.id, { name: comic.name, author: comic.author })
  }
  for (const comic of tagIndexComics.value) {
    if (!byId.has(comic.id)) {
      byId.set(comic.id, { name: comic.name, author: comic.author })
    }
  }
  for (const comicId of comicIds) {
    const hit = byId.get(comicId)
    if (hit !== undefined) {
      meta[String(comicId)] = hit
    }
  }
  return meta
}

/// 批量操作按用户看到的顺序逐本处理：先按当前列表（筛选时是命中集）的展示顺序，
/// 不在当前列表里的选中项（跨页等）接在后面，仍保持各自的选中顺序。
function orderByListOrder(ids: number[]): number[] {
  const list = groupViewOpen.value
    ? groupComics.value
    : filterActive.value
      ? filteredIndexComics.value
      : displayedComics.value
  const shown = list.map((comic) => comic.id)
  const position = new Map(shown.map((id, index) => [id, index]))
  const inList = ids
    .filter((id) => position.has(id))
    .sort((left, right) => (position.get(left) ?? 0) - (position.get(right) ?? 0))
  return [...inList, ...ids.filter((id) => !position.has(id))]
}

function orderedSelection() {
  return orderByListOrder([...selectedIds.value])
}

/// 取消收藏：只移除收藏，不删除本地文件；逐本调用和桌面收藏按钮同一个命令
async function unfavoriteSelected() {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  const comicIds = [...selectedIds.value]
  const current = favoriteRequest()
  if (folderId.value === TEMP_FOLDER_ID) {
    removalDone.value = 0
    removalTotal.value = comicIds.length
    removing.value = true
    try {
      const { count, undo } = await removeTemporaryWithUndo(comicIds)
      if (current()) exit()
      if (count) showUndo(t('favorite.unfavorited', { count }), undo)
    } catch (error) {
      console.error(error)
      message.error(t('favorite.failedCount', { count: comicIds.length }))
    } finally {
      removing.value = false
    }
    return
  }
  dialog.warning({
    title: t('favorite.unfavoriteTitle'),
    content: t('favorite.unfavoriteConfirm', { count: comicIds.length }),
    positiveText: t('favorite.unfavorite'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      if (current()) void runUnfavorite(comicIds)
    },
  })
}

async function runUnfavorite(comicIds: number[]) {
  const current = favoriteRequest()
  removing.value = true
  removalDone.value = 0
  removalTotal.value = comicIds.length
  let removed = 0
  let failed = 0
  try {
    for (const comicId of comicIds) {
      if (!current()) return
      try {
        const result = await commands.toggleFavorite(comicId)
        if (!current()) return
        if (result.status === 'error') {
          failed += 1
          console.error(result.error)
        } else {
          store.favoriteChanges.set(comicId, false)
          removed += 1
        }
      } catch (error) {
        failed += 1
        console.error(error)
      }
      removalDone.value += 1
    }
  } finally {
    removing.value = false
  }

  if (!current()) return
  exit()
  clearListCache(MEMORY_KEY)
  // 整页取消完就回空态：从第一页重新拉当前文件夹，计数与标签一起刷新
  page.value = 1
  await load(1)
  if (tagsExpanded.value || filterActive.value) {
    await refreshTagData()
  }

  const parts = [t('favorite.unfavorited', { count: removed })]
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
    message.warning(parts.join('，'), { duration: 8000 })
  } else {
    message.success(parts.join('，'), { duration: 8000 })
  }
}

/// 下拉刷新：回到第一页并丢掉旧的位置记忆；索引和标签都建过时顺手增量更新
async function refresh() {
  // 分组视图的数据是本地的，下拉刷新直接回顶即可
  if (groupViewOpen.value) {
    scrollToTop()
    return
  }
  clearListMemory(MEMORY_KEY)
  clearListCache(MEMORY_KEY)
  exit()
  page.value = 1
  const current = favoriteRequest()
  await load(1)
  if (!current()) return
  if (tagsExpanded.value || filterActive.value) {
    await refreshTagData()
  }
  // 后台进行，不挡住列表：进度显示在顶部那一小条
  if (!current()) return
  if (folderId.value !== TEMP_FOLDER_ID) void autoRefreshIndex()
  scrollToTop()
}

/// 加载失败后的重试：只重拉第一页，不触发索引更新
async function retryLoad() {
  page.value = 1
  await load(1)
  scrollToTop()
}

const { pullDistance, refreshing } = usePullRefresh(refresh)

const saved = readListMemory(MEMORY_KEY)
const savedState = (() => {
  if (saved === undefined) {
    return undefined
  }
  try {
    const state = JSON.parse(saved.context) as {
      uid?: string
      folderId?: number
      tags?: string[]
      search?: string
    }
    return state.uid === store.userProfile?.uid ? state : undefined
  } catch (error) {
    console.error(error)
    return undefined
  }
})()

if (typeof savedState?.folderId === 'number') {
  folderId.value = savedState.folderId
  keyword.value = savedState.search ?? ''
  activeKeyword.value = savedState.search ?? ''
}

let firstVisit = true
watch(
  () => store.userProfile?.uid,
  async (uid) => {
    const restoreCache = firstVisit && !!uid
    firstVisit = false
    // 切换账号可以直接从 A 切到 B，中途不一定有退出登录事件。
    if (!restoreCache) {
      requestId++
      clearListMemory(MEMORY_KEY)
      clearListCache(MEMORY_KEY)
      folderId.value = uid ? 0 : TEMP_FOLDER_ID
      comics.value = []
      total.value = 0
      serverPageSize.value = 0
      folders.value = []
      page.value = 1
      exit()
      activeFilter.value = null
      transfers.value?.reset()
      resetAccountIndex()
      selectedTags.value = []
      keyword.value = ''
      activeKeyword.value = ''
      folderCounts.value = new Map()
      folderCountsLoading.value = false
      groupViewOpen.value = false
      await load(1)
      return
    }

    if (folderId.value === TEMP_FOLDER_ID) {
      folderId.value = 0
      page.value = 1
    }
    const current = favoriteRequest()
    // 有缓存且是同一收藏夹 / 筛选条件：直接复用，返回时秒开
    const cache = readListCache<FavoriteCache>(MEMORY_KEY)
    if (
      cache !== undefined &&
      cache.comics.length > 0 &&
      cache.context === memoryContext()
    ) {
      comics.value = cache.comics
      total.value = cache.total
      serverPageSize.value = cache.serverPageSize
      folders.value = cache.folders
      folderCounts.value = new Map(cache.folderCounts)
      page.value = Math.min(cache.page, pageCount.value)
      // 缓存里的文件夹可能已在服务端删除：静默刷新一次，别让旧名字一直留着
      await refreshFolderList()
      if (!current()) return
      if (
        folderId.value !== 0 &&
        folderId.value !== TEMP_FOLDER_ID &&
        !folders.value.some((folder) => folder.id === folderId.value)
      ) {
        folderId.value = 0
        page.value = 1
        await load(1)
        return
      }
      if (saved !== undefined && savedState?.folderId === folderId.value) {
        await restore(saved.scrollTop)
      }
      return
    }

    const restorePage =
      saved !== undefined && savedState?.folderId === folderId.value ? saved.page : 1
    await load(restorePage)
    if (!current()) return
    const restoreTags =
      savedState?.folderId === folderId.value && (savedState.tags?.length ?? 0) > 0
    const restoreSearch =
      savedState?.folderId === folderId.value && (savedState.search ?? '') !== ''
    // 抽屉开着、要恢复搜索/标签筛选时重读快照：取消收藏后计数要跟着变
    if (tagsExpanded.value || restoreTags || restoreSearch) {
      await refreshTagData()
      if (!current()) return
    }
    // 从详情返回：先把标签筛选恢复出来，再按它算页码
    if (restoreTags && tagIndex.value !== null) {
      selectedTags.value = (savedState?.tags ?? []).filter((tag) =>
        favoriteTags.value.some((item) => item.name === tag),
      )
    }
    if (saved !== undefined && savedState?.folderId === folderId.value) {
      page.value = Math.min(saved.page, pageCount.value)
      await restore(saved.scrollTop)
    }
  },
  { immediate: true, flush: 'sync' },
)

onBeforeUnmount(() => {
  requestId++
  save(page.value, memoryContext())
  writeListCache<FavoriteCache>(MEMORY_KEY, {
    context: memoryContext(),
    page: page.value,
    comics: comics.value,
    total: total.value,
    serverPageSize: serverPageSize.value,
    folders: folders.value,
    folderCounts: folderCounts.value,
  })
})
</script>

<template>
  <section class="screen">
    <pull-refresh-bar :distance="pullDistance" :refreshing="refreshing" />

    <!-- 下拉刷新自动更新索引时的轻量进度 -->
    <div v-if="indexRefreshing" class="index-progress" role="status">
      <span class="mini-spinner" />
      <span>
        {{
          indexRefreshTotal > 0
            ? t('mobile.indexUpdateProgress', {
                done: indexRefreshDone,
                total: indexRefreshTotal,
              })
            : t('mobile.indexUpdating')
        }}
      </span>
    </div>

    <selection-bar
      v-if="selecting"
      :count="selectedCount"
      :busy-text="busyText"
      :disabled="busy"
      :page-count="selectionPage.length"
      @page="selectPage(selectionPage.map(comic => comic.id), $event)"
      @clear="clearSelection"
      @cancel="exit">
      <!-- 没有分组时按钮禁用，外层接住点击给出提示（disabled 按钮自己不收点击） -->
      <span v-if="!groupViewOpen && groups.length === 0" class="add-hint" @click="openAddToGroup">
        <button type="button" disabled>{{ t('favorite.groups.addTo') }}</button>
      </span>
      <button v-else-if="!groupViewOpen" type="button" :disabled="busy" @click="openAddToGroup">
        {{ t('favorite.groups.addTo') }}
      </button>
      <button class="primary" type="button" :disabled="busy" @click="transfers?.startBatch('download')">
        {{ t('favorite.download') }}
      </button>
      <button class="primary" type="button" :disabled="busy" @click="transfers?.startBatch('export')">
        {{ t('comic.export') }}
      </button>
      <button v-if="groupViewOpen" class="danger" type="button" :disabled="busy" @click="removeSelectedFromGroup">
        {{ t('favorite.groups.removeSelected') }}
      </button>
      <button v-if="!groupViewOpen" class="danger" type="button" :disabled="busy" @click="unfavoriteSelected">
        {{ t('favorite.unfavorite') }}
      </button>
    </selection-bar>

    <div v-if="store.userProfile === undefined && folderId !== TEMP_FOLDER_ID" class="empty">
      <button class="primary" type="button" @click="emit('login')">{{ t('app.login') }}</button>
    </div>

    <template v-else>
      <!-- 分组视图：只显示组内漫画，下载 / 导出 / 长按多选都沿用收藏夹那套 -->
      <template v-if="groupViewOpen">
        <div class="group-head">
          <div class="group-head-row">
            <button class="group-back" type="button" @click="closeGroupView">
              ← {{ t('favorite.groups.back') }}
            </button>
            <span class="group-name" :title="activeGroup?.name">{{ activeGroup?.name }}</span>
            <span class="group-total">
              {{ t('favorite.groups.count', { count: activeGroup?.comicIds.length ?? 0 }) }}
            </span>
          </div>
          <div class="group-manage">
            <button type="button" @click="renameActiveGroup">
              {{ t('favorite.groups.rename') }}
            </button>
            <button class="danger" type="button" @click="deleteActiveGroup">
              {{ t('favorite.groups.delete') }}
            </button>
          </div>
        </div>

        <!-- 分组内容全在本地（分组 + 快照），没有网络请求，所以只有空态一种占位 -->
        <p v-if="groupComics.length === 0" class="group-view-empty">
          {{ t('favorite.groups.empty') }}
        </p>

        <comic-grid v-else>
          <comic-grid-card
            v-for="(comic, index) in groupComics"
            :key="comic.id"
            :image="coverThumbUrl(comic.id)"
            :eager="index < 6"
            :title="comic.name"
            :author="comic.author"
            :selected="isSelected(comic.id)"
            :selectable="selecting"
            @select="onCardSelect(comic)"
            @longpress="onCardLongPress(comic)" />
        </comic-grid>
      </template>

      <template v-else>
        <div class="browser-row">
          <n-select
            class="folder-select"
            size="medium"
            :value="folderId"
            :options="folderOptions"
            :loading="folderCountsLoading"
            :consistent-menu-width="false"
            @update:value="selectFolder"
            @update:show="onFolderDropdownShow"
            @focus="onFolderDropdownShow(true)" />
          <div class="search-box">
            <ph-magnifying-glass :size="16" class="search-icon" />
            <input
              v-model="keyword"
              class="search-input"
              type="search"
              enterkeyhint="search"
              :placeholder="indexBuilding ? t('favorite.index.building') : t('favorite.index.searchPlaceholder')"
              @focus="onSearchFocus"
              @keyup.enter="applySearch" />
            <button
              v-if="keyword !== '' || activeKeyword !== ''"
              class="search-clear"
              type="button"
              :aria-label="t('common.cancel')"
              @click="clearSearch">
              ×
            </button>
          </div>
        </div>

        <div v-if="filterActive && tagIndex === null" class="index-hint">
          <button type="button" :disabled="indexBuilding" @click="promptBuildIndex(true)">
            {{ indexBuilding ? t('favorite.index.building') : t('favorite.tags.buildIndex') }}
          </button>
        </div>

        <favorite-filter-drawer
          :active="visibleFilter"
          :show-groups="showGroupDrawer"
          :group-count="groups.length"
          :selected-count="selectedTags.length"
          @toggle="toggleFilter">
          <template v-if="visibleFilter === 'groups'">
            <div v-if="groups.length > 0" class="group-grid">
              <favorite-group-card
                v-for="group in groups"
                :key="group.id"
                :name="group.name"
                :count="group.comicIds.length"
                :comic-ids="group.comicIds.slice(0, 4)"
                @open="openGroup(group.id)" />
            </div>
            <p v-else class="group-empty">{{ t('favorite.groups.emptyHint') }}</p>
          </template>

          <div v-else-if="tagsExpanded" class="tag-panel">
            <template v-if="tagIndex === null">
              <div class="tag-no-index">
                <span>{{ t('favorite.tags.noIndex') }}</span>
                <button type="button" :disabled="indexBuilding" @click="promptBuildIndex(true)">
                  {{ indexBuilding ? t('favorite.index.building') : t('favorite.tags.buildIndex') }}
                </button>
              </div>
            </template>

            <template v-else>
              <tag-chips
                v-if="filteredFavoriteTags.length > 0"
                :tags="visibleFavoriteTags"
                :selected="selectedTags"
                @toggle="toggleTag" />
              <div v-if="hasMoreFavoriteTags || canCollapseFavoriteTags" class="tag-more">
                <button v-if="hasMoreFavoriteTags" type="button" @click="loadMoreFavoriteTags">
                  {{ tagExpandLabel(t, remainingFavoriteTags) }}
                </button>
                <button v-if="canCollapseFavoriteTags" type="button" @click="collapseFavoriteTags">
                  {{ t('common.collapse') }}
                </button>
              </div>

              <div class="tag-status">
                <template v-if="tagFetching">
                  <span class="fetching">
                    <span class="mini-spinner" />
                    {{
                      tagFilterActive
                        ? tagProgressText
                        : t('favorite.tags.fetching', { done: tagCached, total: tagTotal })
                    }}
                  </span>
                  <button type="button" @click="cancelTagFetch">
                    {{ t('favorite.tags.cancelFetch') }}
                  </button>
                </template>
                <template v-else>
                  <span>{{ tagProgressText }}</span>
                  <button
                    v-if="tagUnknownCount > 0"
                    type="button"
                    :disabled="indexBuilding"
                    @click="requestTagFetch">
                    {{
                      tagFilterActive
                        ? t('favorite.tags.checkMore')
                        : t('favorite.tags.fetchButton', { count: tagUnknownCount })
                    }}
                  </button>
                  <span v-if="tagCheckFailed > 0" class="tag-failed">
                    {{ t('favorite.tags.fetchFailed', { count: tagCheckFailed }) }}
                  </span>
                </template>
                <button v-if="selectedTags.length > 0" type="button" @click="clearTagFilter">
                  {{ t('favorite.tags.clear') }}
                </button>
              </div>
            </template>
          </div>
        </favorite-filter-drawer>

        <list-status
          v-if="loading || failed || displayedComics.length === 0"
          :loading="loading"
          :failed="failed"
          :empty="!loading && !failed"
          :loading-text="t('favorite.loadingFolder')"
          :failed-text="t('mobile.loadFailedApi', { api: t('tab.favorite') })"
          :empty-text="emptyText"
          @retry="retryLoad" />

        <template v-else>
          <comic-grid>
            <comic-grid-card
              v-for="(comic, index) in displayedComics"
              :key="comic.id"
              :image="coverThumbUrl(comic.id)"
              :eager="index < 6"
              :title="comic.name"
              :author="comic.author"
              :selected="isSelected(comic.id)"
              :selectable="selecting"
              @select="onCardSelect(comic)"
              @longpress="onCardLongPress(comic)" />
          </comic-grid>
          <mobile-pager :page="page" :page-count="pageCount" @update:page="changePage" />
        </template>
      </template>
    </template>

    <favorite-batch-sheets
      ref="transfers"
      :ordered-ids="orderedSelection"
      :favorite-request="favoriteRequest"
      :has-selection="selectedCount > 0"
      :disabled="removing"
      @done="exit" />
  </section>
</template>

<style scoped>
.screen {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 10px 8px;
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  padding: 64px 24px;
  color: #888;
  font-size: 14px;
  text-align: center;
}

.primary {
  padding: 9px 26px;
  border: none;
  border-radius: 999px;
  background: #ff7a00;
  color: #fff;
  font-size: 14px;
}

.browser-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

/* 左列文件夹下拉、右列搜索框：窄屏也不换行 */
.folder-select {
  flex: 0 0 150px;
  width: 150px;
}

.search-box {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 6px;
  min-width: 0;
  height: 34px;
  padding: 0 8px;
  border: 1px solid #e6e6e6;
  border-radius: 10px;
  background: #fff;
}

.search-box:focus-within {
  border-color: #ffb152;
}

.search-icon {
  flex: 0 0 auto;
  color: #999;
}

.search-input {
  flex: 1;
  min-width: 0;
  border: none;
  background: none;
  color: inherit;
  font-size: 13px;
  outline: none;
}

.search-input::-webkit-search-cancel-button {
  display: none;
}

.search-clear {
  flex: 0 0 auto;
  width: 20px;
  height: 20px;
  padding: 0;
  border: none;
  border-radius: 50%;
  background: #f2f2f2;
  color: #777;
  font-size: 14px;
  line-height: 20px;
}

.index-hint {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  color: #888;
  font-size: 12px;
}

.index-hint button {
  padding: 4px 10px;
  border: 1px solid #ffd0a6;
  border-radius: 999px;
  background: #fff7f0;
  color: #d96200;
  font-size: 11px;
}

.tag-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.tag-no-index {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  color: #888;
  font-size: 12px;
}

.tag-no-index button,
.tag-status button {
  padding: 4px 10px;
  border: 1px solid #ffd0a6;
  border-radius: 999px;
  background: #fff7f0;
  color: #d96200;
  font-size: 11px;
  white-space: nowrap;
}

.tag-more {
  display: flex;
  gap: 10px;
  color: #999;
  font-size: 11px;
}

.tag-more button {
  padding: 2px 0;
  border: none;
  background: none;
  color: #d96200;
  font-size: 11px;
}

.tag-failed {
  color: #d03030;
}

.tag-status {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  color: #888;
  font-size: 11px;
}

.fetching {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.mini-spinner {
  width: 11px;
  height: 11px;
  border: 2px solid #ffd6b0;
  border-top-color: #ff7a00;
  border-radius: 50%;
  animation: spin 0.7s linear infinite;
}

@keyframes spin {
  to {
    transform: rotate(360deg);
  }
}

.index-progress {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 10px;
  border-radius: 999px;
  background: #fff7f0;
  color: #d96200;
  font-size: 11px;
}

.group-empty {
  margin: 0;
  color: #999;
  font-size: 12px;
}

/* 分组视图的空态：居中一行，和列表页的占位观感一致 */
.group-view-empty {
  margin: 0;
  padding: 64px 24px;
  color: #888;
  font-size: 13px;
  text-align: center;
}

/* 「添加到分组」没有分组时：禁用按钮不收点击，由外层给出提示 */
.add-hint {
  display: inline-flex;
  flex: 0 0 auto;
}

.add-hint > button {
  pointer-events: none;
}

.group-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 8px;
}

/* 分组视图头部：返回全部、组名、本数和管理按钮 */
.group-head {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 8px 10px;
  border-radius: 12px;
  background: #fff;
}

.group-head-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.group-back {
  flex: 0 0 auto;
  padding: 5px 10px;
  border: 1px solid #ffd0a6;
  border-radius: 999px;
  background: #fff7f0;
  color: #d96200;
  font-size: 12px;
  white-space: nowrap;
}

.group-name {
  overflow: hidden;
  font-size: 14px;
  font-weight: 600;
  white-space: nowrap;
  text-overflow: ellipsis;
}

.group-total {
  flex: 0 0 auto;
  margin-left: auto;
  color: #999;
  font-size: 11px;
  white-space: nowrap;
}

.group-manage {
  display: flex;
  gap: 6px;
}

.group-manage button {
  padding: 4px 10px;
  border: 1px solid #e6e6e6;
  border-radius: 999px;
  background: #fafafa;
  color: #555;
  font-size: 11px;
}

.group-manage button.danger {
  border-color: #ffd3cc;
  background: #ffece8;
  color: #d03030;
}
</style>
