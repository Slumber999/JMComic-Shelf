<script setup lang="ts">
import { computed, h, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { PhFolderSimple, PhMagnifyingGlass, PhTag } from '@phosphor-icons/vue'
import { NButton, NInput, NSelect, useDialog, useMessage } from 'naive-ui'
import { commands } from '../../bindings.ts'
import type {
  Comic,
  ComicInFavorite,
  DownloadFormat,
  FavoritesFolderIndex,
  GetFavoriteResult,
  LocalTag,
} from '../../bindings.ts'
import { showError } from '../../errors.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { coverThumbUrl } from '../../reader/protocol.ts'
import { tagExpandLabel, useTagCloudPaging } from '../../tagCloudPaging.ts'
import { hideRareTags, RARE_TAG_MIN_COUNT } from '../../hideRareTags.ts'
import ComicGrid from '../components/ComicGrid.vue'
import ComicGridCard from '../components/ComicGridCard.vue'
import FavoriteGroupCard from '../components/FavoriteGroupCard.vue'
import FormatChooseSheet from '../components/FormatChooseSheet.vue'
import BatchChapterSheet from '../components/BatchChapterSheet.vue'
import ChapterChooseSheet from '../components/ChapterChooseSheet.vue'
import type { ChapterOption } from '../components/ChapterChooseSheet.vue'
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
import { useFavoriteGroups } from '../useFavoriteGroups.ts'
import { useOverlayLayer } from '../useNavStack.ts'
import type { DetailTarget, MobileScreen } from '../useNavStack.ts'

/// 收藏夹服务端每页约 20 条（与桌面一致：一次并取两页 = 40 条）
const SERVER_PAGES_PER_PAGE = 2
/// 标签逐本核对的上限：一次筛选最多请求这么多本，取到的会永久缓存
const TAG_FETCH_BUDGET = 240
const TAG_FETCH_CHUNK = 60
const MEMORY_KEY = 'favorite'
/// 临时收藏夹的伪文件夹 id（纯本地）
const TEMP_FOLDER_ID = -1

const { t } = useI18n()
const store = useStore()
const { scrollToTop } = useScreenScroll()
const { save, restore } = useListMemory(MEMORY_KEY)
const dialog = useDialog()
const message = useMessage()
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
const comics = ref<ComicInFavorite[]>([])
const total = ref(0)
/// 服务端每页条数：只用来估算建立索引要扫几页
const serverPageSize = ref(0)
const page = ref(1)
const loading = ref(false)
const failed = ref(false)
const busyAction = ref<'download' | 'exportCbz' | 'exportPdf' | 'unfavorite' | ''>('')
const batchDone = ref(0)
const batchTotal = ref(0)
/// 导出 PDF 前先逐本取详情核对「有没有已下载章节」，这段时间进度报「正在检查」
const checkingPdfSkips = ref(false)
const selectAllBusy = ref(false)
const allFavoriteIds = ref<number[]>()
const { selecting, selectedIds, selectedCount, isSelected, enter, toggle, setAll, exit } =
  useSelection()

/// 收藏分组：完全本地（localStorage），只引用 comicId，不参与收藏夹的内容与顺序
const {
  groups,
  findFavoriteGroup,
  createFavoriteGroup,
  renameFavoriteGroup,
  deleteFavoriteGroup,
  addComicsToGroup,
  removeComicsFromGroup,
  setGroupMeta,
} = useFavoriteGroups()
const groupViewOpen = ref(false)
const activeGroupId = ref('')
const activeGroup = computed(() =>
  activeGroupId.value === '' ? undefined : findFavoriteGroup(activeGroupId.value),
)
/// 分组视图的漫画：按 comicIds 顺序取收藏夹里的详情，已经不在收藏夹的跳过
/// 组内漫画直接用建组/加入时记下的标题、作者快照渲染，不请求服务端
const groupComics = computed(() => {
  const group = activeGroup.value
  if (group === undefined) {
    return []
  }
  return group.comicIds.map((comicId) => {
    const meta = group.meta[String(comicId)]
    return {
      id: comicId,
      name: meta?.name ?? `JM${comicId}`,
      author: meta?.author ?? '',
    }
  })
})
/// 分组抽屉只在「全部」收藏夹显示；展开状态只在本会话里，每次进来默认收起
const showGroupDrawer = computed(() => folderId.value === 0)
const groupsExpanded = ref(false)

// 分组视图压在收藏夹这一屏里：返回键先收起分组，再走原来的屏幕返回
useOverlayLayer(groupViewOpen)

watch(groupViewOpen, (open) => {
  if (open) {
    return
  }
  // 退出分组视图：清掉选中与当前分组
  activeGroupId.value = ''
  exit()
})

onMounted(() => registerSelection('favorite', { active: () => selecting.value, exit }))
onBeforeUnmount(() => registerSelection('favorite'))

/// 下载 / 导出共用通用格式弹层：选定格式后才开始批量操作
const downloadSheetShowing = ref(false)
const exportSheetShowing = ref(false)

/// 批量操作的目标：每本带一份「这次处理哪些章节」，多章漫画先让用户决定
interface BatchPlan {
  comic: Comic
  ids: number[]
  skip: boolean
}
const pendingPlans = ref<BatchPlan[]>([])
/// 多章漫画的决策弹层：跳过 / 逐本选章节 / 全部
const batchSheetShowing = ref(false)
const batchSheetMode = ref<'download' | 'export'>('download')
const multiChapterNames = ref<string[]>([])
/// 「选择章节」时逐本弹章节面板
const pickShowing = ref(false)
const pickQueue = ref<number[]>([])
const pickIndex = ref(0)
const pickComic = ref<Comic>()
const pickDefaultIds = ref<number[]>([])
/// 逐本选择时的「第 x / y 本」
const pickTotal = ref(0)
const pickCurrent = ref(0)
/// 取详情期间先挡住重复点击（批量前要先知道每本有几章）
const preparing = ref(false)
/// 详情缓存：同一本再操作一次不用重新请求
const detailCache = new Map<number, Comic>()
const downloadFormat = ref<DownloadFormat>('Jpeg')
/// 导出格式只记住这次的选择，用来给面板高亮默认项
const exportFormat = ref<'pdf' | 'cbz'>('pdf')

/// 下载格式选项：顺序按枚举书写顺序，文案与详情页共用
const DOWNLOAD_FORMATS: Record<DownloadFormat, { label: string; hintKey: string }> = {
  Jpeg: { label: 'jpg', hintKey: 'mobile.downloadJpegHint' },
  Png: { label: 'png', hintKey: 'mobile.downloadPngHint' },
  Webp: { label: 'webp', hintKey: 'mobile.downloadWebpHint' },
}
const DOWNLOAD_FORMAT_ORDER = Object.keys(DOWNLOAD_FORMATS) as DownloadFormat[]
const downloadFormatOptions = computed(() =>
  DOWNLOAD_FORMAT_ORDER.map((format) => ({
    value: format,
    label: DOWNLOAD_FORMATS[format].label,
    hint: t(DOWNLOAD_FORMATS[format].hintKey),
  })),
)
/// PDF 只能用本地图片生成：提示里就写明没下载的会跳过，确认时再报具体本数
const exportFormatOptions = computed(() => [
  { value: 'pdf', label: 'PDF', hint: t('mobile.batchPdfHint') },
  { value: 'cbz', label: 'CBZ', hint: t('mobile.exportCbzHint') },
])

function isDownloadFormat(value: string | null): value is DownloadFormat {
  return value !== null && DOWNLOAD_FORMAT_ORDER.some((format) => format === value)
}

/// 上次选的下载格式与详情页共用同一个键：只决定面板打开时高亮哪一项
const DOWNLOAD_FORMAT_KEY = 'mobile:downloadFormat'

function rememberedDownloadFormat(): DownloadFormat {
  try {
    const saved = localStorage.getItem(DOWNLOAD_FORMAT_KEY)
    if (isDownloadFormat(saved)) {
      return saved
    }
  } catch {
    // 忽略 localStorage 读取失败
  }
  return store.config?.downloadFormat ?? 'Jpeg'
}

function rememberDownloadFormat(format: DownloadFormat) {
  try {
    localStorage.setItem(DOWNLOAD_FORMAT_KEY, format)
  } catch {
    // 忽略 localStorage 写入失败
  }
}

/// 标签快照：标签计数和 comicId -> 标签都由后端缓存提供，前端不自己算
const tagIndex = ref<FavoritesFolderIndex | null>(null)
const favoriteTags = ref<LocalTag[]>([])
const comicTags = ref<Map<number, string[]>>(new Map())
const tagTotal = ref(0)
const tagCached = ref(0)
const selectedTags = ref<string[]>([])
/// 搜索框：keyword 是输入中的文字，activeKeyword 是回车生效的搜索词
const keyword = ref('')
const activeKeyword = ref('')
const tagsExpanded = ref(false)
const indexBuilding = ref(false)
const tagFetching = ref(false)
const tagFetchCancelled = ref(false)
const tagCheckFailed = ref(0)
/// 本会话里已经确认过核对代价的收藏夹：再点标签不重复弹提示
const tagCheckConfirmed = new Set<number>()
const indexPromptDismissed = new Set<number>()
/// 下拉刷新自动更新索引的轻量进度：total 是这次要补标签的新收藏数，0 表示还在扫索引
const indexRefreshing = ref(false)
const indexRefreshDone = ref(0)
const indexRefreshTotal = ref(0)
/// 连点收藏夹/翻页时只认最后一次请求
let requestId = 0

const busy = computed(() => busyAction.value !== '' || selectAllBusy.value || preparing.value)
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
const tagIndexComics = computed(() => tagIndex.value?.comics ?? [])
const tagUnknownCount = computed(() => Math.max(0, tagTotal.value - tagCached.value))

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

/// 选中模式顶栏的进度：下载 / 导出都按本数报 x/y，PDF 先报「正在检查」
const busyText = computed(() => {
  if (selectAllBusy.value || preparing.value) {
    return t('mobile.batchPreparing')
  }
  if (busyAction.value === '') {
    return ''
  }
  const progress = (action: string) =>
    t('mobile.batchProgress', { action, done: batchDone.value, total: batchTotal.value })
  if (busyAction.value === 'download') {
    return progress(t('mobile.batchDownloading'))
  }
  if (busyAction.value === 'unfavorite') {
    return progress(t('favorite.unfavorite'))
  }
  return progress(
    busyAction.value === 'exportPdf' && checkingPdfSkips.value
      ? t('mobile.pdfChecking')
      : t('mobile.batchExporting'),
  )
})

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
  try {
    const result = await commands.getFavoriteFolder(0, 1, 'FavoriteTime')
    if (result.status === 'error') return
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
  loading.value = true
  failed.value = false
  try {
    if (folders.value.length === 0) {
      await refreshFolderList()
    }
    const list = await commands.getTempFavorites()
    total.value = list.length
    serverPageSize.value = LIST_PAGE_SIZE
    page.value = nextPage
    comics.value = slicePage(list, nextPage, LIST_PAGE_SIZE)
    allFavoriteIds.value = list.map((comic) => comic.id)
    const next = new Map(folderCounts.value)
    next.set(TEMP_FOLDER_ID, list.length)
    folderCounts.value = next
  } catch (error) {
    console.error(error)
    failed.value = true
  } finally {
    loading.value = false
  }
}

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
  // 刷新失败时保留已经拿到的这一页，只弹一条轻提示
  const hadData = comics.value.length > 0

  try {
    const results = await Promise.all(
      Array.from({ length: SERVER_PAGES_PER_PAGE }, (_, index) =>
        retryResult(() => commands.getFavoriteFolder(folderId.value, firstServerPage + index, 'FavoriteTime')),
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
  try {
    if (store.userProfile === undefined) {
      folderCounts.value = new Map([[TEMP_FOLDER_ID, (await commands.getTempFavorites()).length]])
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
    const next = new Map(folderCounts.value)
    for (const entry of results) {
      if (entry !== undefined) {
        next.set(entry[0], entry[1])
      }
    }
    next.set(TEMP_FOLDER_ID, (await commands.getTempFavorites()).length)
    folderCounts.value = next
  } catch (error) {
    console.error(error)
  } finally {
    folderCountsLoading.value = false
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
  await loadFavoritesIndex()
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
    await loadFavoritesIndex()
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

async function loadFavoritesIndex() {
  if (store.userProfile === undefined) {
    return
  }
  const targetFolder = folderId.value
  const index = await commands.getFavoritesIndex(targetFolder)
  // 读的时候换了收藏夹：这份结果属于上一个目录，丢掉
  if (folderId.value !== targetFolder) {
    return
  }
  tagIndex.value = index
  if (index === null) {
    favoriteTags.value = []
    comicTags.value = new Map()
    tagTotal.value = 0
    tagCached.value = 0
  }
}

/// 读标签快照：纯本地读缓存文件，不发请求
async function loadFavoriteTags() {
  if (store.userProfile === undefined) {
    return
  }
  const targetFolder = folderId.value
  const snapshot = await commands.getFavoritesTags(targetFolder)
  if (folderId.value !== targetFolder) {
    return
  }
  favoriteTags.value = snapshot.tags
  comicTags.value = new Map(snapshot.comics.map((comic) => [comic.id, comic.tags]))
  tagTotal.value = snapshot.total
  tagCached.value = snapshot.cached
}

async function refreshTagData() {
  if (store.userProfile === undefined) {
    return
  }
  await loadFavoritesIndex()
  if (tagIndex.value !== null) {
    await loadFavoriteTags()
  }
}

/// 下拉刷新时自动增量更新索引：只对「索引已建过 + 标签已建立」的收藏夹生效，
async function autoRefreshIndex() {
  if (indexRefreshing.value || store.userProfile === undefined) {
    return
  }
  // 索引是本地文件，先读一次：没建过就直接返回
  const index = await commands.getFavoritesIndex(folderId.value)
  if (index === null) {
    return
  }
  tagIndex.value = index
  await loadFavoriteTags()
  if (tagCached.value === 0) {
    return
  }

  const targetFolder = folderId.value
  const knownIds = new Set(tagIndexComics.value.map((comic) => comic.id))
  indexRefreshing.value = true
  indexRefreshDone.value = 0
  indexRefreshTotal.value = 0
  try {
    const result = await commands.updateFavoritesIndex(targetFolder)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    // 扫描期间换了收藏夹：结果已经属于别的目录，直接作废
    if (folderId.value !== targetFolder) {
      return
    }
    await loadFavoritesIndex()
    await loadFavoriteTags()
    // 新收藏还没有标签：用「补标签」同一套命令按本数报进度
    const newIds = tagIndexComics.value
      .filter(
        (comic) => !knownIds.has(comic.id) && comicTags.value.get(comic.id) === undefined,
      )
      .slice(0, TAG_FETCH_BUDGET)
      .map((comic) => comic.id)
    indexRefreshTotal.value = newIds.length
    for (let offset = 0; offset < newIds.length; offset += TAG_FETCH_CHUNK) {
      if (folderId.value !== targetFolder) {
        break
      }
      const chunk = newIds.slice(offset, offset + TAG_FETCH_CHUNK)
      const fetched = await commands.fetchComicTags(chunk, chunk.length)
      if (fetched.status === 'error') {
        showError(fetched.error)
        break
      }
      await loadFavoriteTags()
      indexRefreshDone.value = Math.min(indexRefreshTotal.value, offset + chunk.length)
      if (fetched.data.fetched === 0) {
        break
      }
    }
  } catch (error) {
    console.error(error)
  } finally {
    indexRefreshing.value = false
  }
}

/// 首次按标签筛选/搜索要先有本地索引：先问一句，过程里用「正在建立索引…」占位
function promptBuildIndex(force = false) {
  if (indexBuilding.value || (!force && indexPromptDismissed.has(folderId.value))) {
    return
  }
  const pages = serverPageSize.value > 0 ? Math.ceil(total.value / serverPageSize.value) : 0
  dialog.warning({
    title: t('favorite.index.buildTitle'),
    content: () =>
      h('div', { style: 'display:flex;flex-direction:column;gap:6px' }, [
        h('div', t('favorite.index.buildScope')),
        h('div', t('favorite.index.buildTime', { total: total.value, pages })),
        h('div', t('favorite.index.buildStaleNote')),
      ]),
    positiveText: t('favorite.index.buildConfirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => void buildIndex(),
    onNegativeClick: () => indexPromptDismissed.add(folderId.value),
  })
}

async function buildIndex() {
  indexBuilding.value = true
  try {
    const result = await commands.buildFavoritesIndex(folderId.value)
    if (result.status === 'error') {
      showError(result.error)
      return
    }
    await refreshTagData()
    message.success(t('favorite.index.built', { total: result.data.total }))
  } finally {
    indexBuilding.value = false
  }
}


/// 开始核对前的代价提示：每个收藏夹本会话只问一次
function requestTagFetch() {
  if (tagFetching.value || tagUnknownCount.value === 0 || tagIndex.value === null) {
    return
  }
  if (tagCheckConfirmed.has(folderId.value)) {
    void fetchMissingTags()
    return
  }

  const count = Math.min(tagUnknownCount.value, TAG_FETCH_BUDGET)
  dialog.warning({
    title: t('favorite.tags.fetchTitle'),
    content: () => h('div', t('favorite.tags.fetchSimple', { count })),
    positiveText: t('favorite.tags.fetchConfirm'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      tagCheckConfirmed.add(folderId.value)
      void fetchMissingTags()
    },
  })
}

/// 分批补标签：每核完一批就刷新快照，筛选结果随缓存一点点变多；可随时停止
async function fetchMissingTags() {
  if (tagFetching.value || tagIndex.value === null) {
    return
  }
  tagFetchCancelled.value = false
  tagCheckFailed.value = 0
  tagFetching.value = true
  try {
    let budget = TAG_FETCH_BUDGET
    while (budget > 0 && !tagFetchCancelled.value) {
      const ids = tagIndexComics.value
        .filter((comic) => comicTags.value.get(comic.id) === undefined)
        .slice(0, Math.min(TAG_FETCH_CHUNK, budget))
        .map((comic) => comic.id)
      if (ids.length === 0) {
        break
      }
      const result = await commands.fetchComicTags(ids, ids.length)
      if (result.status === 'error') {
        showError(result.error)
        break
      }
      budget -= ids.length
      tagCheckFailed.value += result.data.failed
      await loadFavoriteTags()
      // 一本都没取到：多半是网络或登录问题，别在这儿无限转
      if (result.data.fetched === 0) {
        break
      }
    }
  } finally {
    tagFetching.value = false
  }
}

function cancelTagFetch() {
  if (!tagFetching.value) {
    return
  }
  tagFetchCancelled.value = true
  message.info(t('favorite.tags.fetchStopped'))
}

async function toggleTagsDrawer() {
  const next = !tagsExpanded.value
  tagsExpanded.value = next
  if (next) {
    groupsExpanded.value = false
  }
  if (!next) {
    return
  }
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
  favoriteTags.value = []
  comicTags.value = new Map()
  tagIndex.value = null
  tagTotal.value = 0
  tagCached.value = 0
  tagCheckFailed.value = 0
  allFavoriteIds.value = undefined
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

/// 打开分组：取一次收藏夹全量数据，只显示组内的那几本；列表本身的顺序不动
async function openGroup(groupId: string) {
  if (busy.value || selecting.value) {
    return
  }
  exit()
  activeGroupId.value = groupId
  groupViewOpen.value = true
  void backfillGroupMeta(groupId)
  scrollToTop()
}

/// 老分组（或建组时不在当前页的漫画）没有标题/作者快照：用本地收藏索引补上并落盘，
/// 索引是本地文件，不联网。补不到的先用「JM号」占位。
async function backfillGroupMeta(groupId: string) {
  const group = findFavoriteGroup(groupId)
  if (group === undefined || store.userProfile === undefined) {
    return
  }
  const missing = group.comicIds.filter((id) => group.meta[String(id)] === undefined)
  if (missing.length === 0) {
    return
  }
  const index = await commands.getFavoritesIndex(0)
  if (index === null || index.comics === undefined) {
    return
  }
  const byId = new Map(index.comics.map((comic) => [comic.id, comic]))
  const patch: Record<string, { name: string; author: string }> = {}
  for (const comicId of missing) {
    const hit = byId.get(comicId)
    if (hit !== undefined) {
      patch[String(comicId)] = { name: hit.name, author: hit.author }
    }
  }
  if (Object.keys(patch).length === 0) {
    return
  }
  setGroupMeta(groupId, patch)
}

function toggleGroupsDrawer() {
  const next = !groupsExpanded.value
  groupsExpanded.value = next
  if (next) {
    tagsExpanded.value = false
  }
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

function closeGroupView() {
  if (!groupViewOpen.value) {
    return
  }
  groupViewOpen.value = false
  scrollToTop()
}

/// 创建 / 重命名共用一个输入弹窗：默认值预填，确认时去掉首尾空格
function promptGroupName(
  title: string,
  initial: string,
  confirmText: string,
  onConfirm: (name: string) => void,
) {
  let name = initial
  dialog.warning({
    title,
    content: () =>
      h(NInput, {
        defaultValue: initial,
        maxlength: 24,
        placeholder: t('favorite.groups.namePlaceholder'),
        'onUpdate:value': (value: string) => {
          name = value
        },
      }),
    positiveText: confirmText,
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      const trimmed = name.trim()
      if (trimmed === '') {
        message.warning(t('favorite.groups.nameEmpty'))
        return false
      }
      onConfirm(trimmed)
      return true
    },
  })
}

/// 把当前选中的漫画收进新分组：只写本地，收藏夹内容与顺序都不变
function createGroupFromSelection() {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  const comicIds = orderByListOrder([...selectedIds.value])
  const defaultName = t('favorite.groups.defaultName', { n: groups.value.length + 1 })
  promptGroupName(
    t('favorite.groups.createTitle'),
    defaultName,
    t('favorite.groups.create'),
    (name) => {
      createFavoriteGroup(name, comicIds, groupMetaFor(comicIds))
      // 建完顺手展开抽屉，能立刻看到新分组的四宫格
      groupsExpanded.value = true
  tagsExpanded.value = false
      message.success(t('favorite.groups.createSuccess', { name, count: comicIds.length }))
      exit()
    },
  )
}

/// 没有分组时「添加到分组」只提示一句，不弹空列表
function showNoGroupHint() {
  createGroupFromSelection()
}

/// 添加到已有分组：弹分组列表，点哪个就追加进哪个，重复的跳过并报本数
function openAddToGroup() {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  if (groups.value.length === 0) {
    showNoGroupHint()
    return
  }
  const comicIds = orderByListOrder([...selectedIds.value])
  const picker = dialog.warning({
    title: t('favorite.groups.addTitle'),
    content: () =>
      h(
        'div',
        { style: 'display:flex;flex-direction:column;gap:6px' },
        groups.value.map((group) =>
          h(
            'button',
            {
              type: 'button',
              style:
                'padding:8px 10px;border:1px solid #eee;border-radius:10px;background:#fafafa;color:#333;font-size:13px;text-align:left',
              onClick: () => {
                const result = addComicsToGroup(group.id, comicIds, groupMetaFor(comicIds))
                picker.destroy()
                exit()
                if (result.added === 0) {
                  message.info(
                    t('favorite.groups.addSkippedAll', {
                      name: group.name,
                      skipped: result.skipped,
                    }),
                  )
                  return
                }
                if (result.skipped > 0) {
                  message.success(
                    t('favorite.groups.addPartial', {
                      name: group.name,
                      added: result.added,
                      skipped: result.skipped,
                    }),
                  )
                  return
                }
                message.success(
                  t('favorite.groups.addDone', { name: group.name, count: result.added }),
                )
              },
            },
            `${group.name}（${t('favorite.groups.count', { count: group.comicIds.length })}）`,
          ),
        ),
      ),
    action: () =>
      h('div', { style: 'display:flex;justify-content:flex-end;gap:8px' }, [
        h(
          NButton,
          {
            size: 'small',
            onClick: () => {
              picker.destroy()
              createGroupFromSelection()
            },
          },
          { default: () => t('favorite.new') },
        ),
        h(
          NButton,
          { size: 'small', onClick: () => picker.destroy() },
          { default: () => t('common.cancel') },
        ),
      ]),
  })
}

function renameActiveGroup() {
  const group = activeGroup.value
  if (group === undefined) {
    return
  }
  promptGroupName(t('favorite.groups.renameTitle'), group.name, t('favorite.groups.save'), (name) => {
    renameFavoriteGroup(group.id, name)
    message.success(t('favorite.groups.renamed', { name }))
  })
}

/// 删除分组只删本地记录：收藏夹里的漫画、顺序、分页都不受影响
function deleteActiveGroup() {
  const group = activeGroup.value
  if (group === undefined) {
    return
  }
  dialog.warning({
    title: t('favorite.groups.deleteTitle'),
    content: t('favorite.groups.deleteConfirm', { name: group.name }),
    positiveText: t('favorite.groups.delete'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => {
      deleteFavoriteGroup(group.id)
      groupViewOpen.value = false
      message.success(t('favorite.groups.deleted', { name: group.name }))
    },
  })
}

/// 移除选中：只把 comicId 从分组里去掉，漫画仍在收藏夹里
function removeSelectedFromGroup() {
  const group = activeGroup.value
  if (group === undefined || selectedCount.value === 0 || busy.value) {
    return
  }
  const count = selectedIds.value.size
  removeComicsFromGroup(group.id, [...selectedIds.value])
  exit()
  message.success(t('favorite.groups.removeDone', { count }))
}

async function loadSelectionScope(): Promise<number[] | undefined> {
  if (groupViewOpen.value) {
    return groupComics.value.map((comic) => comic.id)
  }
  if (filterActive.value) {
    return filteredIndexComics.value.map((comic) => comic.id)
  }
  if (allFavoriteIds.value !== undefined) {
    return allFavoriteIds.value
  }

  selectAllBusy.value = true
  try {
    const result = await commands.getAllFavoriteComics(folderId.value, 'FavoriteTime')
    if (result.status === 'error') {
      showError(result.error)
      return undefined
    }
    allFavoriteIds.value = result.data.map((comic) => comic.id)
    return allFavoriteIds.value
  } catch (error) {
    console.error(error)
    return undefined
  } finally {
    selectAllBusy.value = false
  }
}

async function selectAll() {
  const ids = await loadSelectionScope()
  if (ids !== undefined) {
    setAll(ids)
  }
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

/// 并行取选中漫画的详情并缓存
async function loadSelectedComics(): Promise<Comic[]> {
  const ids = orderByListOrder([...selectedIds.value])
  preparing.value = true
  batchDone.value = 0
  batchTotal.value = ids.length
  try {
    const results = await Promise.all(
      ids.map(async (id) => {
        const cached = detailCache.get(id)
        if (cached !== undefined) {
          return cached
        }
        try {
          const result = await retryResult(() => commands.getComic(id))
          if (result.status === 'error') {
            console.error(result.error)
            return undefined
          }
          detailCache.set(id, result.data)
          return result.data
        } catch (error) {
          console.error(error)
          return undefined
        } finally {
          batchDone.value += 1
        }
      }),
    )
    return results.filter((comic): comic is Comic => comic !== undefined)
  } finally {
    preparing.value = false
  }
}

/// 批量入口：多章漫画先问怎么处理
async function startBatch(mode: 'download' | 'export') {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  batchSheetMode.value = mode
  const comics = await loadSelectedComics()
  if (comics.length === 0) {
    message.warning(t('mobile.startFailed'))
    return
  }
  pendingPlans.value = comics.map((comic) => ({
    comic,
    ids:
      mode === 'download'
        ? comic.chapterInfos.filter((chapter) => chapter.isDownloaded !== true).map((chapter) => chapter.chapterId)
        : comic.chapterInfos.map((chapter) => chapter.chapterId),
    skip: false,
  }))

  const multi = pendingPlans.value.filter((plan) => plan.comic.chapterInfos.length > 1)
  if (multi.length === 0) {
    openFormatSheet()
    return
  }
  multiChapterNames.value = multi.map((plan) => plan.comic.name)
  batchSheetShowing.value = true
}

/// 多章漫画的处理方式
function onBatchChoice(choice: 'skip' | 'pick' | 'all') {
  batchSheetShowing.value = false
  if (choice === 'skip') {
    for (const plan of pendingPlans.value) {
      if (plan.comic.chapterInfos.length > 1) {
        plan.skip = true
      }
    }
    openFormatSheet()
    return
  }
  if (choice === 'all') {
    openFormatSheet()
    return
  }

  pickQueue.value = pendingPlans.value
    .map((plan, index) => (plan.comic.chapterInfos.length > 1 ? index : -1))
    .filter((index) => index >= 0)
  pickTotal.value = pickQueue.value.length
  nextPick()
}

function nextPick() {
  const index = pickQueue.value.shift()
  if (index === undefined) {
    openFormatSheet()
    return
  }
  const plan = pendingPlans.value[index]
  pickIndex.value = index
  pickCurrent.value = pickTotal.value - pickQueue.value.length
  pickComic.value = plan.comic
  pickDefaultIds.value = plan.ids
  pickShowing.value = true
}

const pickStepText = computed(() =>
  pickTotal.value > 1
    ? t('mobile.chapterChooseStep', { current: pickCurrent.value, total: pickTotal.value })
    : undefined,
)

const pickChapters = computed<ChapterOption[]>(() =>
  (pickComic.value?.chapterInfos ?? []).map((chapter) => ({
    id: chapter.chapterId,
    title: chapter.chapterTitle,
    downloaded: chapter.isDownloaded === true,
  })),
)

function onChapterPick(ids: number[]) {
  const plan = pendingPlans.value[pickIndex.value]
  if (plan !== undefined) {
    plan.ids = ids
  }
  pickShowing.value = false
  nextPick()
}

/// 章节范围定下来后弹格式面板
function openFormatSheet() {
  if (batchSheetMode.value === 'download') {
    downloadFormat.value = rememberedDownloadFormat()
    downloadSheetShowing.value = true
    return
  }
  exportSheetShowing.value = true
}

/// 选定格式后逐本建下载任务
async function downloadWithFormat(value: string) {
  if (!isDownloadFormat(value) || selectedCount.value === 0 || busy.value) {
    return
  }
  const format = value
  busyAction.value = 'download'
  batchDone.value = 0
  batchTotal.value = pendingPlans.value.length
  let created = 0
  let alreadyDownloaded = 0
  let failed = 0
  try {
    // 只改内存，写盘交给统一保存
    if (store.config !== undefined) {
      store.config.downloadFormat = format
    }
    rememberDownloadFormat(format)
    downloadSheetShowing.value = false
    // 按列表顺序逐本建任务
    for (const plan of pendingPlans.value) {
      if (plan.skip) {
        batchDone.value += 1
        continue
      }
      if (plan.ids.length === 0) {
        alreadyDownloaded += 1
        batchDone.value += 1
        continue
      }
      try {
        // 只建选中章节的任务
        await commands.createDownloadTasks(plan.comic, plan.ids)
        created += 1
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
  }

  const parts = [t('favorite.createdTasks', { created })]
  if (alreadyDownloaded > 0) {
    parts.push(t('favorite.allDownloaded', { count: alreadyDownloaded }))
  }
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
  }
  if (failed > 0) {
    message.warning(parts.join('，'), { duration: 8000 })
  } else {
    message.success(parts.join('，'), { duration: 8000 })
  }
  exit()
}

/// 选定格式后关面板，再按格式走各自的批量导出
async function exportWithFormat(value: string) {
  if (busy.value || (value !== 'pdf' && value !== 'cbz')) {
    return
  }
  exportFormat.value = value
  exportSheetShowing.value = false
  if (value === 'pdf') {
    await exportSelectedPdf()
  } else {
    await exportSelectedCbz()
  }
}

/// 逐本导出 cbz：免下载直出，每本一个导出任务，失败只影响这一本
async function exportSelectedCbz() {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  const plans = pendingPlans.value.filter((plan) => !plan.skip && plan.ids.length > 0)
  busyAction.value = 'exportCbz'
  batchDone.value = 0
  batchTotal.value = plans.length
  let exported = 0
  let failed = 0
  try {
    for (const plan of plans) {
      try {
        // 按选中的章节导（全部时就是所有章节）
        const result = await commands.exportCbzChaptersWithoutDownload(plan.comic, plan.ids)
        if (result.status === 'error') {
          failed += 1
          console.error(result.error)
        } else {
          exported += 1
        }
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
  }

  const parts: string[] = []
  if (exported > 0) {
    parts.push(t('favorite.exportedMsg', { count: exported }))
  }
  if (failed > 0) {
    parts.push(t('favorite.failedCount', { count: failed }))
  }
  if (parts.length === 0) {
    parts.push(t('mobile.batchFailed', { count: plans.length }))
  }
  const summary = parts.join('，')
  if (failed > 0) {
    message.warning(summary, { duration: 8000 })
  } else {
    message.success(summary, { duration: 8000 })
  }
  if (exported > 0) {
    exit()
  }
}

/// 导出 PDF 前把「未下载的会跳过」讲清楚：用户确认后才继续
function confirmPdfSkips(count: number): Promise<boolean> {
  return new Promise((resolve) => {
    dialog.warning({
      title: t('mobile.pdfSkipTitle'),
      content: t('mobile.pdfSkipConfirm', { count }),
      positiveText: t('mobile.pdfSkipContinue'),
      negativeText: t('common.cancel'),
      onPositiveClick: () => resolve(true),
      onNegativeClick: () => resolve(false),
      onClose: () => resolve(false),
      onMaskClick: () => resolve(false),
    })
  })
}

/// 逐本导出 pdf：PDF 只能由本地图片生成，先取详情挑出有已下载章节的，
/// 其余的跳过并在开始前提示本数
async function exportSelectedPdf() {
  const plans = pendingPlans.value.filter((plan) => !plan.skip && plan.ids.length > 0)
  if (plans.length === 0 || busy.value) {
    return
  }
  busyAction.value = 'exportPdf'
  checkingPdfSkips.value = true
  batchDone.value = 0
  batchTotal.value = plans.length
  const ready: { comic: Comic; ids: number[] }[] = []
  let skipped = 0
  let failed = 0
  let exported = 0
  try {
    // 选中的章节里有已下载的才能进 PDF：一章都没有的整本跳过
    for (const plan of plans) {
      const downloaded = new Set(
        plan.comic.chapterInfos
          .filter((chapter) => chapter.isDownloaded === true)
          .map((chapter) => chapter.chapterId),
      )
      const ids = plan.ids.filter((id) => downloaded.has(id))
      if (ids.length === 0) {
        skipped += 1
      } else {
        ready.push({ comic: plan.comic, ids })
      }
      batchDone.value += 1
    }

    // 有会被跳过的就先问一句，取消就留在选中模式
    if (skipped > 0 && !(await confirmPdfSkips(skipped))) {
      return
    }

    checkingPdfSkips.value = false
    batchDone.value = 0
    batchTotal.value = ready.length
    for (const item of ready) {
      try {
        const result = await commands.exportPdfChapters(item.comic, item.ids)
        if (result.status === 'error') {
          failed += 1
          console.error(result.error)
        } else {
          exported += 1
        }
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
    checkingPdfSkips.value = false
  }

  const parts: string[] = []
  if (exported > 0) {
    parts.push(t('mobile.pdfExported', { count: exported }))
  }
  if (skipped > 0) {
    parts.push(t('mobile.pdfSkipped', { count: skipped }))
  }
  if (failed > 0) {
    parts.push(t('mobile.pdfFailed', { count: failed }))
  }
  if (parts.length === 0) {
    parts.push(t('mobile.batchFailed', { count: plans.length }))
  }
  const summary = parts.join('，')
  if (skipped > 0 || failed > 0) {
    message.warning(summary, { duration: 8000 })
  } else {
    message.success(summary, { duration: 8000 })
  }
  if (exported > 0) {
    exit()
  }
}

/// 取消收藏：只移除收藏，不删除本地文件；逐本调用和桌面收藏按钮同一个命令
async function unfavoriteSelected() {
  if (selectedCount.value === 0 || busy.value) {
    return
  }
  const comicIds = [...selectedIds.value]
  dialog.warning({
    title: t('favorite.unfavoriteTitle'),
    content: t('favorite.unfavoriteConfirm', { count: comicIds.length }),
    positiveText: t('favorite.unfavorite'),
    negativeText: t('common.cancel'),
    onPositiveClick: () => void runUnfavorite(comicIds),
  })
}

async function runUnfavorite(comicIds: number[]) {
  busyAction.value = 'unfavorite'
  batchDone.value = 0
  batchTotal.value = comicIds.length
  let removed = 0
  let failed = 0
  try {
    for (const comicId of comicIds) {
      try {
        const result =
          folderId.value === TEMP_FOLDER_ID
            ? await commands.removeTempFavorite(comicId)
            : await commands.toggleFavorite(comicId)
        if (result.status === 'error') {
          failed += 1
          console.error(result.error)
        } else {
          removed += 1
        }
      } catch (error) {
        failed += 1
        console.error(error)
      }
      batchDone.value += 1
    }
  } finally {
    busyAction.value = ''
  }

  exit()
  allFavoriteIds.value = undefined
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
  allFavoriteIds.value = undefined
  page.value = 1
  await load(1)
  if (tagsExpanded.value || filterActive.value) {
    await refreshTagData()
  }
  // 后台进行，不挡住列表：进度显示在顶部那一小条
  void autoRefreshIndex()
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
    return JSON.parse(saved.context) as {
      folderId?: number
      tags?: string[]
      search?: string
    }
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

watch(
  () => store.userProfile,
  async (profile) => {
    if (profile !== undefined && folderId.value === TEMP_FOLDER_ID) {
      folderId.value = 0
      page.value = 1
    }

    if (profile === undefined) {
      clearListCache(MEMORY_KEY)
      folderId.value = TEMP_FOLDER_ID
      comics.value = []
      total.value = 0
      folders.value = []
      page.value = 1
      exit()
      tagIndex.value = null
      favoriteTags.value = []
      comicTags.value = new Map()
      tagTotal.value = 0
      tagCached.value = 0
      tagCheckFailed.value = 0
      selectedTags.value = []
      keyword.value = ''
      activeKeyword.value = ''
      folderCounts.value = new Map()
      allFavoriteIds.value = undefined
      groupViewOpen.value = false
      tagCheckConfirmed.clear()
      indexPromptDismissed.clear()
      tagFetchCancelled.value = true
      await load(1)
      return
    }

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
    const restoreTags =
      savedState?.folderId === folderId.value && (savedState.tags?.length ?? 0) > 0
    const restoreSearch =
      savedState?.folderId === folderId.value && (savedState.search ?? '') !== ''
    // 抽屉开着、要恢复搜索/标签筛选时重读快照：取消收藏后计数要跟着变
    if (tagsExpanded.value || restoreTags || restoreSearch) {
      await refreshTagData()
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
  { immediate: true },
)

onBeforeUnmount(() => {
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
      @cancel="exit">
      <button type="button" :disabled="busy" @click="selectAll">
        {{ t('mobile.selectAll') }}
      </button>
      <!-- 没有分组时按钮禁用，外层接住点击给出提示（disabled 按钮自己不收点击） -->
      <span v-if="!groupViewOpen && groups.length === 0" class="add-hint" @click="showNoGroupHint">
        <button type="button" disabled>{{ t('favorite.groups.addTo') }}</button>
      </span>
      <button v-else-if="!groupViewOpen" type="button" :disabled="busy" @click="openAddToGroup">
        {{ t('favorite.groups.addTo') }}
      </button>
      <button class="primary" type="button" :disabled="busy" @click="startBatch('download')">
        {{ t('favorite.download') }}
      </button>
      <button class="primary" type="button" :disabled="busy" @click="startBatch('export')">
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

        <div class="filter-drawer" :class="{ 'groups-open': groupsExpanded, 'tags-open': tagsExpanded }">
          <div class="filter-tabs">
            <button
              v-if="showGroupDrawer"
              class="filter-tab group-tab"
              :class="{ open: groupsExpanded }"
              type="button"
              :aria-expanded="groupsExpanded"
              @click="toggleGroupsDrawer">
              <ph-folder-simple :size="14" />
              <span>{{ t('favorite.groups.toggle', { count: groups.length }) }}</span>
            </button>
            <button
              class="filter-tab tag-tab"
              :class="{ open: tagsExpanded }"
              type="button"
              :aria-expanded="tagsExpanded"
              @click="toggleTagsDrawer">
              <ph-tag :size="14" />
              <span>
                {{
                  selectedTags.length > 0
                    ? t('mobile.tagsSelected', { count: selectedTags.length })
                    : t('mobile.tagFilter')
                }}
              </span>
            </button>
          </div>

          <div v-if="groupsExpanded && showGroupDrawer" class="group-panel">
            <div v-if="groups.length > 0" class="group-grid">
              <favorite-group-card
                v-for="group in groups"
                :key="group.id"
                :name="group.name"
                :count="group.comicIds.length"
                :comic-ids="group.comicIds.slice(0, 4)"
                @open="openGroup(group.id)" />
            </div>
          </div>

          <div v-if="tagsExpanded && !groupsExpanded" class="tag-panel">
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
        </div>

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

    <!-- 选中项里有多章漫画：先决定跳过 / 逐本选章节 / 全部章节 -->
    <batch-chapter-sheet
      v-model:showing="batchSheetShowing"
      :mode="batchSheetMode"
      :names="multiChapterNames"
      @choose="onBatchChoice" />

    <!-- 逐本选章节：和详情页共用同一张章节面板 -->
    <chapter-choose-sheet
      v-if="pickComic !== undefined"
      v-model:showing="pickShowing"
      :mode="batchSheetMode"
      :chapters="pickChapters"
      :default-selected="pickDefaultIds"
      :comic-name="pickComic.name"
      :step-text="pickStepText"
      @confirm="onChapterPick" />

    <!-- 下载 / 导出格式面板：选定后才开始批量操作，取消则什么都不做 -->
    <format-choose-sheet
      v-model:showing="downloadSheetShowing"
      :title="t('mobile.downloadChooseTitle')"
      :options="downloadFormatOptions"
      :selected="downloadFormat"
      :busy="busy"
      @confirm="downloadWithFormat" />

    <format-choose-sheet
      v-model:showing="exportSheetShowing"
      :title="t('mobile.exportChooseTitle')"
      :options="exportFormatOptions"
      :selected="exportFormat"
      :busy="busy"
      @confirm="exportWithFormat" />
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

.filter-drawer {
  --curve: 12px;
  margin-top: -4px;
  background: transparent;
}

.filter-tabs {
  display: flex;
  gap: 8px;
}

.filter-tab {
  display: flex;
  flex: 1;
  align-items: center;
  gap: 6px;
  min-width: 0;
  padding: 9px 12px;
  border: 1px solid #e8e8e8;
  position: relative;
  border-radius: 12px;
  background: #fff;
  color: #555;
  font-size: 13px;
  text-align: left;
}

.filter-tab.open {
  border-bottom: 0;
  border-left-color: transparent;
  border-right-color: transparent;
  padding-bottom: 10px;
  color: #333;
  font-weight: 600;
}

.filter-tab.group-tab.open,
.filter-tab.tag-tab.open {
  border-radius: 12px 12px 0 0;
}

.filter-drawer .group-panel,
.filter-drawer .tag-panel {
  margin-top: var(--curve);
  padding: 10px 12px 12px;
  border-radius: 0 0 12px 12px;
  background: #fff;
}

.filter-drawer.groups-open .group-panel {
  border-top-left-radius: 0;
  border-top-right-radius: 12px;
}

.filter-drawer.tags-open .tag-panel {
  border-top-left-radius: 12px;
  border-top-right-radius: 0;
}

.filter-drawer.tags-open .tag-tab::after,
.filter-drawer.groups-open .group-tab::after {
  position: absolute;
  top: 100%;
  z-index: 4;
  height: var(--curve);
  background: #fff;
  content: '';
}

.filter-drawer.tags-open .tag-tab::after {
  right: 0;
  left: calc(-1 * var(--curve) - 1px);
  -webkit-mask: radial-gradient(circle at 0 0, transparent 0 var(--curve), #000 var(--curve));
  mask: radial-gradient(circle at 0 0, transparent 0 var(--curve), #000 var(--curve));
}

.filter-drawer.groups-open .group-tab::after {
  right: calc(-1 * var(--curve) - 1px);
  left: 0;
  -webkit-mask: radial-gradient(circle at 100% 0, transparent 0 var(--curve), #000 var(--curve));
  mask: radial-gradient(circle at 100% 0, transparent 0 var(--curve), #000 var(--curve));
}

.tag-toggle {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 9px 12px;
  border: none;
  border-radius: 12px;
  background: none;
  color: #555;
  font-size: 13px;
  text-align: left;
}

.drawer-action {
  margin-left: auto;
  color: #999;
  font-size: 12px;
}

.tag-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 12px 12px;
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

.tag-empty {
  margin: 0;
  color: #999;
  font-size: 12px;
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

/* 分组抽屉：与标签抽屉同一套观感，默认收起 */
.group-drawer {
  border-radius: 12px;
  background: #fff;
}

.group-toggle {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 9px 12px;
  border: none;
  border-radius: 12px;
  background: none;
  color: #555;
  font-size: 13px;
  text-align: left;
}

.group-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 0 12px 12px;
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