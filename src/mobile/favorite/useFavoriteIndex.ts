import { computed, h, ref, watch, type Ref } from 'vue'
import { useDialog, useMessage } from 'naive-ui'
import { commands, type FavoritesFolderIndex, type LocalTag } from '../../bindings.ts'
import type { useFavoriteRequests } from '../../favoriteFolders.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { showError } from '../../errors.ts'

/// 标签逐本核对的上限：一次筛选最多请求这么多本，取到的会永久缓存
const TAG_FETCH_BUDGET = 240
const TAG_FETCH_CHUNK = 60

interface IndexOptions {
  folderId: Readonly<Ref<number>>
  serverPageSize: Readonly<Ref<number>>
  total: Readonly<Ref<number>>
  favoriteRequest: ReturnType<typeof useFavoriteRequests>
}

export function useFavoriteIndex({ folderId, serverPageSize, total, favoriteRequest }: IndexOptions) {
  const { t } = useI18n()
  const store = useStore()
  const dialog = useDialog()
  const message = useMessage()
  /// 标签快照：标签计数和 comicId -> 标签都由后端缓存提供，前端不自己算
  const tagIndex = ref<FavoritesFolderIndex | null>(null)
  const favoriteTags = ref<LocalTag[]>([])
  const comicTags = ref<Map<number, string[]>>(new Map())
  const tagTotal = ref(0)
  const tagCached = ref(0)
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
  const tagIndexComics = computed(() => tagIndex.value?.comics ?? [])
  const tagUnknownCount = computed(() => Math.max(0, tagTotal.value - tagCached.value))

  function clearIndex() {
    tagIndex.value = null
    favoriteTags.value = []
    comicTags.value = new Map()
    tagTotal.value = tagCached.value = tagCheckFailed.value = 0
    indexBuilding.value = indexRefreshing.value = tagFetching.value = false
    indexRefreshDone.value = indexRefreshTotal.value = 0
  }

  function resetAccountIndex() {
    clearIndex()
    tagCheckConfirmed.clear()
    indexPromptDismissed.clear()
    tagFetchCancelled.value = true
  }

  watch(folderId, clearIndex, { flush: 'sync' })

  async function loadFavoritesIndex() {
    if (store.userProfile === undefined) {
      return
    }
    const current = favoriteRequest('index')
    const index = await commands.getFavoritesIndex(folderId.value)
    // 读的时候换了收藏夹：这份结果属于上一个目录，丢掉
    if (!current()) {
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
    const current = favoriteRequest('tags')
    const snapshot = await commands.getFavoritesTags(folderId.value)
    if (!current()) {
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
    const current = favoriteRequest()
    await loadFavoritesIndex()
    if (!current() || tagIndex.value === null) {
      return
    }
    await loadFavoriteTags()
    if (!current() || tagCached.value === 0) {
      return
    }

    const targetFolder = folderId.value
    const knownIds = new Set(tagIndexComics.value.map((comic) => comic.id))
    indexRefreshing.value = true
    indexRefreshDone.value = 0
    indexRefreshTotal.value = 0
    try {
      const result = await commands.updateFavoritesIndex(targetFolder)
      if (!current()) return
      if (result.status === 'error') {
        showError(result.error)
        return
      }
      await loadFavoritesIndex()
      if (!current()) return
      await loadFavoriteTags()
      if (!current()) return
      // 新收藏还没有标签：用「补标签」同一套命令按本数报进度
      const newIds = tagIndexComics.value
        .filter(
          (comic) => !knownIds.has(comic.id) && comicTags.value.get(comic.id) === undefined,
        )
        .slice(0, TAG_FETCH_BUDGET)
        .map((comic) => comic.id)
      indexRefreshTotal.value = newIds.length
      for (let offset = 0; offset < newIds.length; offset += TAG_FETCH_CHUNK) {
        if (!current()) {
          break
        }
        const chunk = newIds.slice(offset, offset + TAG_FETCH_CHUNK)
        const fetched = await commands.fetchComicTags(chunk, chunk.length)
        if (!current()) return
        if (fetched.status === 'error') {
          showError(fetched.error)
          break
        }
        await loadFavoriteTags()
        if (!current()) return
        indexRefreshDone.value = Math.min(indexRefreshTotal.value, offset + chunk.length)
        if (fetched.data.fetched === 0) {
          break
        }
      }
    } catch (error) {
      console.error(error)
    } finally {
      if (current()) indexRefreshing.value = false
    }
  }

  /// 首次按标签筛选/搜索要先有本地索引：先问一句，过程里用「正在建立索引…」占位
  function promptBuildIndex(force = false) {
    if (indexBuilding.value || (!force && indexPromptDismissed.has(folderId.value))) {
      return
    }
    const pages = serverPageSize.value > 0 ? Math.ceil(total.value / serverPageSize.value) : 0
    const current = favoriteRequest()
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
      onPositiveClick: () => { if (current()) void buildIndex() },
      onNegativeClick: () => { if (current()) indexPromptDismissed.add(folderId.value) },
    })
  }

  async function buildIndex() {
    const current = favoriteRequest()
    indexBuilding.value = true
    try {
      const result = await commands.buildFavoritesIndex(folderId.value)
      if (!current()) return
      if (result.status === 'error') {
        showError(result.error)
        return
      }
      await refreshTagData()
      if (!current()) return
      message.success(t('favorite.index.built', { total: result.data.total }))
    } finally {
      if (current()) indexBuilding.value = false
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
    const current = favoriteRequest()
    dialog.warning({
      title: t('favorite.tags.fetchTitle'),
      content: () => h('div', t('favorite.tags.fetchSimple', { count })),
      positiveText: t('favorite.tags.fetchConfirm'),
      negativeText: t('common.cancel'),
      onPositiveClick: () => {
        if (!current()) return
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
    const current = favoriteRequest()
    tagFetchCancelled.value = false
    tagCheckFailed.value = 0
    tagFetching.value = true
    try {
      let budget = TAG_FETCH_BUDGET
      while (budget > 0 && !tagFetchCancelled.value && current()) {
        const ids = tagIndexComics.value
          .filter((comic) => comicTags.value.get(comic.id) === undefined)
          .slice(0, Math.min(TAG_FETCH_CHUNK, budget))
          .map((comic) => comic.id)
        if (ids.length === 0) {
          break
        }
        const result = await commands.fetchComicTags(ids, ids.length)
        if (!current()) return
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
      if (current()) tagFetching.value = false
    }
  }

  function cancelTagFetch() {
    if (!tagFetching.value) {
      return
    }
    tagFetchCancelled.value = true
    message.info(t('favorite.tags.fetchStopped'))
  }

  return {
    tagIndex, favoriteTags, comicTags, tagIndexComics, tagTotal, tagCached, tagUnknownCount,
    indexBuilding, indexRefreshing, indexRefreshDone, indexRefreshTotal, tagFetching, tagCheckFailed,
    loadFavoritesIndex, loadFavoriteTags, refreshTagData, autoRefreshIndex, promptBuildIndex,
    requestTagFetch, cancelTagFetch, resetAccountIndex,
  }
}
