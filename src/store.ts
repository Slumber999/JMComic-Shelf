import { defineStore } from 'pinia'
import { CurrentTabName, ExportProgressData, NovelReaderTarget, ProgressData, ProgressesPaneTabName } from './types.ts'
import { showError } from './errors.ts'
import { clearPendingNovelTarget, setPendingNovelTarget } from './reader/novelTarget.ts'
import {
  CategoryResp,
  Comic,
  commands,
  Config,
  GetFavoriteResult,
  GetUserProfileRespData,
  GetWeeklyResult,
  LocalLibrarySource,
  NovelMeta,
  SearchResult,
} from './bindings.ts'

import { computed, nextTick, reactive, ref, watch } from 'vue'

export const useStore = defineStore('store', () => {
  const config = ref<Config>()
  const userProfile = ref<GetUserProfileRespData>()
  // 当前会话的收藏变更优先于列表加载时的旧快照。
  const favoriteChanges = reactive(new Map<number, boolean>())
  const indexedFavorites = ref(new Set<number>())
  watch(
    () => userProfile.value?.uid,
    async (uid, _, onCleanup) => {
      favoriteChanges.clear()
      indexedFavorites.value.clear()
      if (!uid) return
      let stale = false
      onCleanup(() => {
        stale = true
      })
      try {
        const index = await commands.getFavoritesIndex(0)
        if (!stale && index) indexedFavorites.value = new Set(index.comics.map((item) => item.id))
      } catch (error) {
        console.error(error)
      }
    },
    { flush: 'sync' },
  )
  function isBookmarked(id: number, value?: boolean) {
    return favoriteChanges.get(id) ?? value ?? indexedFavorites.value.has(id)
  }
  const pickedComic = ref<Comic>()
  /// 「详情」页签显示哪本小说：和 pickedComic 共用同一个页签，同一时间只有一个有值
  const pickedNovel = ref<NovelMeta>()
  const currentTabName = ref<CurrentTabName>('search')
  /// 待搜索的关键词：别的页面点作者名时写进来，搜索页看到就去搜
  const pendingSearch = ref<string>()
  /// 待搜索的小说关键词：小说详情点作者/标签时写进来，小说页看到就去搜
  const pendingNovelSearch = ref<string>()
  const progresses = ref<Map<number, ProgressData>>(new Map())
  /// 导出进度：和下载进度并排放在「未完成 / 已完成」两个页签里
  const exportProgresses = ref<Map<string, ExportProgressData>>(new Map())
  const taskCounts = computed(() => {
    let completed = 0
    let failed = 0
    for (const { state } of progresses.value.values()) {
      if (state === 'Completed') completed++
      if (state === 'Failed') failed++
    }
    for (const { state } of exportProgresses.value.values()) {
      if (state === 'End') completed++
      if (state === 'Error') failed++
    }
    return { completed, failed, unfinished: progresses.value.size + exportProgresses.value.size - completed }
  })
  const getFavoriteResult = ref<GetFavoriteResult>()
  const searchResult = ref<SearchResult>()
  const progressesPaneTabName = ref<ProgressesPaneTabName>('uncompleted')
  const getWeeklyResult = ref<GetWeeklyResult>()
  const localFilesRevision = ref(0)
  const tempFavoritesRevision = ref(0)
  const downloadedComics = ref<Comic[]>([])
  // 阅读器目标：传 comic = 本地优先；只传 comicId = 可以从网络读；chapterIndex 可选（手机端直接定位章节）
  const readerTarget = ref<{ comic?: Comic; comicId?: number; chapterIndex?: number }>()
  const openingReaderKeys = reactive(new Set<string>())
  // 小说阅读目标：与 readerTarget 并列的另一套，同一时间只会显示其中一个
  const novelReaderTarget = ref<NovelReaderTarget>()
  const categoryResp = ref<CategoryResp>()
  // 本地库存读「下载目录」还是「导出目录」
  const localLibrarySource = ref<LocalLibrarySource>('DownloadDir')

  const detailRequest = ref<{ id: number; failed: boolean }>()
  watch(
    currentTabName,
    (tab) => {
      if (tab !== 'chapter') detailRequest.value = undefined
    },
    { flush: 'sync' },
  )

  /// 跳到搜索页搜这个关键词（点作者名用）
  function searchByKeyword(keyword: string) {
    pendingSearch.value = keyword
    currentTabName.value = 'search'
  }

  /// 跳到小说页搜这个关键词（点小说的作者名/标签用）
  function searchNovelsByKeyword(keyword: string) {
    pendingNovelSearch.value = keyword
    currentTabName.value = 'novel'
  }

  function pickComic(comic: Comic) {
    detailRequest.value = undefined
    pickedComic.value = comic
    pickedNovel.value = undefined
    currentTabName.value = 'chapter'
  }

  /// 在「详情」页签看这本小说：只带列表里那本，详情由页签自己去取
  function pickNovel(novel: NovelMeta) {
    detailRequest.value = undefined
    pickedNovel.value = novel
    pickedComic.value = undefined
    currentTabName.value = 'chapter'
  }

  /// 阅读目标的去重键：同一本 + 同一章节算同一个目标
  function readerKey(target: { comic?: Comic; comicId?: number; chapterIndex?: number }): string {
    return `${target.comic?.id ?? target.comicId ?? 0}:${target.chapterIndex ?? ''}`
  }

  /// 这个目标是不是正在打开：卡片 / 详情页的阅读按钮用它显示 spinner 并禁用
  function isOpeningReader(target: { comic?: Comic; comicId?: number; chapterIndex?: number }): boolean {
    return openingReaderKeys.has(readerKey(target))
  }

  /// chapterIndex 是可选的起始章节（手机端用）；不传时阅读器按原有逻辑恢复进度
  async function openReader(target: { comic?: Comic; comicId?: number; chapterIndex?: number }) {
    const key = readerKey(target)
    if (openingReaderKeys.has(key)) {
      return
    }
    openingReaderKeys.add(key)
    try {
      if (desktopReader) {
        const result = await commands.openReaderWindow({
          comic: target.comic ?? null,
          comicId: target.comicId ?? null,
        })
        if (result.status === 'error') showError(result.error)
        return
      }
      readerTarget.value = target
      // 等阅读器挂上去再放开按钮，别让用户以为没点上
      await nextTick()
    } finally {
      // 再留一点时间让阅读器自己的 loading 交接，然后恢复按钮
      window.setTimeout(() => openingReaderKeys.delete(key), 600)
    }
  }

  // 由桌面外壳指定，旧配置中的 splitReader 不再决定当前平台的行为。
  let desktopReader = false
  function useDesktopReader() {
    desktopReader = true
  }

  async function openNovelReader(target: NovelReaderTarget) {
    if (!desktopReader) {
      novelReaderTarget.value = target
      return
    }
    setPendingNovelTarget(target)
    const result = await commands.openReaderWindow({ comic: null, comicId: null })
    if (result.status === 'error') {
      clearPendingNovelTarget()
      showError(result.error)
    }
  }

  function setLocalLibrarySource(source: LocalLibrarySource) {
    localLibrarySource.value = source
  }

  return {
    detailRequest,
    config,
    userProfile,
    favoriteChanges,
    isBookmarked,
    pickedComic,
    pickedNovel,
    pickComic,
    pickNovel,
    currentTabName,
    pendingSearch,
    pendingNovelSearch,
    searchByKeyword,
    searchNovelsByKeyword,
    progresses,
    exportProgresses,
    taskCounts,
    getFavoriteResult,
    searchResult,
    progressesPaneTabName,
    getWeeklyResult,
    localFilesRevision,
    tempFavoritesRevision,
    downloadedComics,
    readerTarget,
    useDesktopReader,
    openReader,
    isOpeningReader,
    novelReaderTarget,
    openNovelReader,
    categoryResp,
    localLibrarySource,
    setLocalLibrarySource,
  }
})
