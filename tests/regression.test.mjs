import assert from 'node:assert/strict'
import { after, test } from 'node:test'
import { createServer } from 'vite'
import { createPinia, setActivePinia } from 'pinia'
import { effectScope, nextTick, ref } from 'vue'

// 用项目已有的 Vite 转译 TypeScript，不启动 WebView 或访问真实数据。
const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
const load = (path) => server.ssrLoadModule('/src/' + path + '.ts')
const data = new Map()
let reads = 0
globalThis.window = new EventTarget()
globalThis.localStorage = {
  get length() {
    return data.size
  },
  key: (i) => Array.from(data.keys())[i],
  getItem(key) {
    reads++
    return data.get(key) ?? null
  },
  setItem: (key, value) => data.set(key, value),
  removeItem: (key) => data.delete(key),
}
function notify(key) {
  window.dispatchEvent(Object.assign(new Event('storage'), { key, storageArea: localStorage }))
}

test('滚动阅读按实际页高定位，长章节只需读取少数页面的位置', async () => {
  const { pageAtOffset } = await load('reader/pageAtOffset')
  const pages = [0, 23, 60, 61, 1234].map((offsetTop) => ({ offsetTop }))
  assert.equal(pageAtOffset(pages, -5), 0)
  assert.equal(pageAtOffset(pages, 60), 2)
  assert.equal(pageAtOffset(pages, 1233), 3)
  assert.equal(pageAtOffset(pages, 9999), 4)
  let reads = 0
  const long = Array.from({ length: 4096 }, (_, i) => ({
    get offsetTop() {
      reads++
      return i * 120
    },
  }))
  assert.equal(pageAtOffset(long, 4090 * 120 + 3), 4090)
  assert.ok(reads <= 13)
})

test('下载和导出合并统计，重试和完成会刷新任务角标', async () => {
  const { useStore } = await load('store')
  const store = useStore(createPinia())
  store.progresses.set(1, { state: 'Failed' })
  store.progresses.set(2, { state: 'Paused' })
  store.exportProgresses.set('a', { state: 'Error' })
  store.exportProgresses.set('b', { state: 'End' })
  assert.deepEqual(store.taskCounts, { completed: 1, failed: 2, unfinished: 3 })
  store.progresses.get(1).state = 'Completed'
  store.exportProgresses.get('a').state = 'Processing'
  store.progresses.delete(2)
  assert.deepEqual(store.taskCounts, { completed: 2, failed: 0, unfinished: 1 })
})

test('点开漫画立即展示详情抽屉，关闭后忽略迟到的响应', async (t) => {
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { openComicDetail } = await load('openComicDetail')
  setActivePinia(createPinia())
  const store = useStore()
  let finish
  const getComic = t.mock.method(commands, 'getComic', () => new Promise((resolve) => (finish = resolve)))
  const pending = openComicDetail(7)
  assert.equal(store.currentTabName, 'chapter')
  assert.deepEqual(store.detailRequest, { id: 7, failed: false })
  assert.equal(await openComicDetail(7), false)
  assert.equal(getComic.mock.callCount(), 1)
  store.currentTabName = 'search'
  finish({ status: 'ok', data: { id: 7 } })
  assert.equal(await pending, false)
  assert.equal(store.detailRequest, undefined)
  assert.equal(store.pickedComic, undefined)
  assert.equal(store.currentTabName, 'search')
})

test('连续点开两本漫画时，后返回的旧请求不会覆盖当前详情', async (t) => {
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { openComicDetail } = await load('openComicDetail')
  setActivePinia(createPinia())
  const store = useStore()
  const pending = new Map()
  t.mock.method(commands, 'getComic', (id) => new Promise((resolve) => pending.set(id, resolve)))
  const first = openComicDetail(1)
  const second = openComicDetail(2)
  pending.get(2)({ status: 'ok', data: { id: 2 } })
  assert.equal(await second, true)
  pending.get(1)({ status: 'ok', data: { id: 1 } })
  assert.equal(await first, false)
  assert.equal(store.pickedComic.id, 2)
})

test('阅读器直接绘制原图，切图高度不能整除时首块保留余行', async () => {
  const { drawPageBlocks } = await load('reader/pageBlocks')
  const image = { naturalWidth: 20, naturalHeight: 11 }
  const rows = []
  const context = {
    drawImage(source, x, y, width, height, dx, dy, dw, dh) {
      assert.equal(source, image)
      assert.deepEqual([x, width, dx, dw, dh], [0, 20, 0, 20, height])
      for (let i = 0; i < height; i++) rows[dy + i] = y + i
    },
  }
  const canvas = { getContext: () => context }
  assert.equal(drawPageBlocks(image, canvas, 3), true)
  assert.deepEqual([canvas.width, canvas.height], [20, 11])
  assert.deepEqual(rows, [6, 7, 8, 9, 10, 3, 4, 5, 0, 1, 2])
  assert.equal(drawPageBlocks(image, { getContext: () => null }, 3), false)
})

test('损坏记录不会截断进度加载，旧版已读数据仍然有效', async () => {
  data.set('reader:1', '{')
  data.set('reader:2', JSON.stringify({ chapter: 3, totalChapters: 7 }))
  data.set('reader-read:2', '{"3":100}')
  const reader = await load('reader/progress')
  assert.equal(reader.getProgress(1), undefined)
  assert.equal(reader.getProgress(2).chapter, 3)
  reader.saveProgress(2, { chapter: 0, totalChapters: 1 })
  assert.equal(reader.getProgress(2), undefined)
  assert.equal(reader.isChapterRead(2, 3), true)
})

test('跨窗口只读有变化的记录，支持删除和清空', async () => {
  const reader = await load('reader/progress')
  const novel = await load('reader/novelProgress')
  await load('reader/history')
  reads = 0
  notify('novel:readerTarget')
  notify('view:other')
  assert.equal(reads, 0)
  data.set('novel:9', '{"chapter":5}')
  notify('novel:9')
  assert.equal(novel.getNovelProgress(9).chapter, 5)
  assert.equal(reads, 1)
  data.delete('novel:9')
  notify('novel:9')
  assert.equal(novel.getNovelProgress(9), undefined)
  data.clear()
  notify(null)
  assert.equal(reader.isChapterRead(2, 3), false)
})

test('历史合并同一本并淘汰最旧记录', async (t) => {
  const history = await load('reader/history')
  let time = 0
  t.mock.method(Date, 'now', () => ++time)
  for (let comicId = 1; comicId <= 500; comicId++) history.recordLocalHistory({ comicId })
  history.recordLocalHistory({ comicId: 1, chapter: 4 })
  history.recordLocalHistory({ comicId: 501 })
  const list = history.listLocalHistory()
  assert.equal(list.length, 500)
  assert.equal(list[1].firstAt, 1)
  assert.equal(list[1].chapter, 4)
  assert.equal(data.has('reader-history:2'), false)
  history.clearLocalHistory()
  assert.equal(history.listLocalHistory().length, 0)
})

test('晚到的监听立即释放，重复关闭不重复解绑', async () => {
  const { eventListeners } = await load('eventListeners')
  const listeners = eventListeners()
  let freed = 0
  let synced = 0
  const add = () =>
    listeners.add(
      Promise.resolve(() => freed++),
      async () => synced++,
    )
  await add()
  const late = add()
  listeners.stop()
  await late
  listeners.stop()
  assert.equal(freed, 2)
  assert.equal(synced, 1)
})

test('下载总数为零时百分比有限，完成显示 100%', async () => {
  const { downloadProgress } = await load('downloadProgress')
  const percentage = (state, done, total) =>
    downloadProgress({ state, downloadedImgCount: done, totalImgCount: total }).percentage
  assert.equal(percentage('Pending', 0, 0), 0)
  assert.equal(percentage('Completed', 0, 0), 100)
  assert.equal(percentage('Downloading', 3, 4), 75)
  assert.equal(percentage('Downloading', 5, 4), 100)
})

test('旧章节详情返回时不会覆盖新章节的评论目标', async (t) => {
  const { commands } = await load('bindings')
  const { useComments } = await load('comments/useComments')
  let finish
  t.mock.method(
    commands,
    'getComic',
    () =>
      new Promise((resolve) => {
        finish = resolve
      }),
  )
  const requests = t.mock.method(commands, 'getComments', async () => ({ status: 'ok', data: { list: [] } }))
  let chapter = { title: 'A', index: 0, total: 2 }
  const state = useComments({ target: () => ({ kind: 'comic', id: 9 }), page: ref(1), chapter: () => chapter })
  const first = state.loadComments()
  const second = state.loadComments()
  chapter = { ...chapter, id: 22 }
  await state.loadComments()
  finish({ status: 'ok', data: { chapterInfos: [{ chapterTitle: 'A', chapterId: 11 }] } })
  await Promise.all([first, second])
  assert.equal(commands.getComic.mock.callCount(), 1)
  assert.equal(requests.mock.callCount(), 1)
  assert.equal(state.resolvedChapterId.value, 22)
  assert.equal(state.loading.value, false)
})

test('退出账号后未完成的通知请求不能恢复红点', async (t) => {
  setActivePinia(createPinia())
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { useNotifications } = await load('notifications/useNotifications')
  const store = useStore()
  const state = useNotifications()
  store.userProfile = { uid: 'one' }
  let finish
  t.mock.method(
    commands,
    'getNotifications',
    () =>
      new Promise((resolve) => {
        finish = resolve
      }),
  )
  const pending = state.refreshNotifications()
  store.userProfile = undefined
  await state.refreshNotifications()
  finish({ status: 'ok', data: { list: [{ id: 1, read: false }] } })
  await pending
  assert.equal(state.notification.value, undefined)
})

test('搜索关键词支持包含、排除和重复点选取消', async () => {
  const { queryTags, toggleQueryTag } = await load('search/queryTags')
  const query = toggleQueryTag('纯爱', '校园', '+')
  assert.equal(query, '纯爱 +校园')
  assert.equal(toggleQueryTag(query, '校园', '-'), '纯爱 -校园')
  assert.equal(toggleQueryTag(query, '校园', '+'), '纯爱')
  assert.deepEqual(queryTags('纯爱  +校园 -奇幻 +校园'), ['+校园', '-奇幻'])
  assert.equal(toggleQueryTag('-奇幻', '奇幻', '-'), '')
})

test('本页全选、反选和清空不会意外退出多选或丢掉其他页的选择', async () => {
  const { useSelection } = await load('mobile/useSelection')
  const state = useSelection()
  state.enter(1)
  state.selectPage([2, 3])
  state.selectPage([2, 2, 4], true)
  assert.deepEqual([...state.selectedIds.value], [1, 3, 4])
  state.clearSelection()
  assert.equal(state.selectedCount.value, 0)
  assert.equal(state.selecting.value, true)
})

test('画廊按原始比例和长图高度上限分列，缺失尺寸时使用默认比例', async () => {
  const { galleryColumns, aspect } = await load('mobile/galleryLayout')
  const items = [2000, 200, 200, 120].map((height) => ({ width: 100, height }))
  const [left, right] = galleryColumns(items, 206, 500)
  assert.deepEqual(left, [items[0], items[3]])
  assert.deepEqual(right, [items[1], items[2]])
  assert.equal(aspect({ width: 0, height: 0 }), 1 / 1.4)
})

test('贴边裁剪按端点取整，最小裁剪区域仍在原图内', async () => {
  const { cropPixels } = await load('mobile/galleryLayout')
  const frame = { width: 333, height: 501 }
  const item = { width: 1000, height: 1501 }
  const rect = { left: 330, top: 500, width: 3, height: 1 }
  assert.deepEqual(cropPixels(rect, frame, item), { x: 984, y: 1485, width: 16, height: 16 })
  assert.deepEqual(cropPixels({ ...frame, top: 0, left: 0 }, frame, item), { x: 0, y: 0, ...item })
  assert.equal(cropPixels(rect, frame, { width: 15, height: 501 }), undefined)
})

test('桌面漫画和小说固定走独立阅读窗口，手机仍可指定章节', async (t) => {
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { readPendingNovelTarget, clearPendingNovelTarget } = await load('reader/novelTarget')
  const calls = []
  t.mock.method(commands, 'openReaderWindow', async (target) => {
    calls.push(target)
    return { status: 'ok' }
  })
  const original = window.setTimeout
  window.setTimeout = (fn) => fn()
  t.after(() => {
    window.setTimeout = original
    clearPendingNovelTarget()
  })
  const desktop = useStore(createPinia())
  desktop.config = { splitReader: false }
  desktop.useDesktopReader()
  await desktop.openReader({ comicId: 42 })
  await desktop.openNovelReader({ nid: 55, novelTitle: '测试', chapters: [{ ncid: 'a' }, { ncid: 'b' }], index: 1 })
  assert.equal(desktop.readerTarget, undefined)
  assert.equal(desktop.novelReaderTarget, undefined)
  assert.equal(readPendingNovelTarget().index, 1)
  const mobile = useStore(createPinia())
  mobile.config = { splitReader: true }
  await mobile.openReader({ comicId: 33, chapterIndex: 2 })
  assert.equal(mobile.readerTarget.chapterIndex, 2)
  assert.deepEqual(calls, [
    { comic: null, comicId: 42 },
    { comic: null, comicId: null },
  ])
})

test('收藏分组仅引用漫画编号，重复添加不增加本数，删除分组不影响其他分组', async () => {
  const { useFavoriteGroups } = await load('mobile/useFavoriteGroups')
  const groups = useFavoriteGroups()
  const a = groups.createFavoriteGroup('A', [1, 2])
  const b = groups.createFavoriteGroup('B', [2])
  assert.deepEqual(groups.addComicsToGroup(a.id, [2, 3]), { added: 1, skipped: 1 })
  assert.deepEqual(groups.findFavoriteGroup(a.id).comicIds, [1, 2, 3])
  groups.deleteFavoriteGroup(a.id)
  assert.deepEqual(groups.findFavoriteGroup(b.id).comicIds, [2])
  groups.deleteFavoriteGroup(b.id)
})

test('搜索页收藏标签按登录账号隔离，失败后重新展开可重试', async (t) => {
  const { useFavoriteTags } = await load('search/useFavoriteTags')
  const { commands } = await load('bindings')
  const pending = []
  t.mock.method(commands, 'getFavoriteTags', () => new Promise((resolve) => pending.push(resolve)))
  setActivePinia(createPinia())
  const { useStore } = await load('store')
  const store = useStore()
  t.mock.method(commands, 'getFavoritesIndex', async () => null)
  const visible = ref(true)
  const scope = effectScope()
  t.after(() => scope.stop())
  const tags = scope.run(() => useFavoriteTags(() => visible.value))
  assert.equal(pending.length, 0)
  visible.value = false
  store.userProfile = { uid: 'a' }
  await nextTick()
  assert.equal(pending.length, 0)
  visible.value = true
  await nextTick()
  store.userProfile = { uid: 'b' }
  await nextTick()
  assert.equal(pending.length, 2)
  pending[1]({ status: 'error' })
  await new Promise((resolve) => setTimeout(resolve, 0))
  visible.value = false
  await nextTick()
  visible.value = true
  await nextTick()
  pending[2]({ status: 'ok', data: [' 校园 ', '', '校园', '日常'] })
  pending[0]({ status: 'ok', data: ['旧账号'] })
  await nextTick()
  assert.deepEqual(tags.value, ['校园', '日常'])
  visible.value = false
  await nextTick()
  visible.value = true
  await nextTick()
  assert.equal(pending.length, 3)
  store.userProfile = undefined
  await nextTick()
  assert.deepEqual(tags.value, [])
})

test('桌面官方标签跨启动读取缓存，过期离线保留，损坏则重新获取', async (t) => {
  const { loadOfficialCategories } = await load('search/officialCategories')
  const { commands } = await load('bindings')
  const key = 'desktop:categories:v1:zh-CN'
  const catalog = { categories: [], blocks: [{ title: '主题', content: ['日常'] }] }
  const fetch = t.mock.method(commands, 'getCategories', async () => ({ status: 'ok', data: catalog }))
  const seen = []
  const start = () => loadOfficialCategories('zh-CN', (value) => seen.push(value))
  data.delete(key)
  await start()
  await start()
  assert.equal(fetch.mock.callCount(), 1)
  assert.deepEqual(seen, [catalog, catalog])
  data.set(key, JSON.stringify({ savedAt: 0, data: catalog }))
  fetch.mock.mockImplementationOnce(async () => ({ status: 'error', error: {} }))
  await start()
  assert.equal(fetch.mock.callCount(), 2)
  assert.deepEqual(seen.at(-1), catalog)
  data.set(key, '{')
  await start()
  assert.equal(fetch.mock.callCount(), 3)
  assert.deepEqual(JSON.parse(data.get(key)).data, catalog)
  data.delete(key)
})

test('收藏操作覆盖旧快照，换账号丢弃前一个账号的书签', async (t) => {
  const { useStore } = await load('store')
  const { commands } = await load('bindings')
  t.mock.method(commands, 'getFavoritesIndex', async () => null)
  const store = useStore(createPinia())
  store.userProfile = { uid: 'a' }
  store.favoriteChanges.set(8, true)
  assert.equal(store.isBookmarked(8, false), true)
  store.favoriteChanges.set(8, false)
  assert.equal(store.isBookmarked(8, true), false)
  store.userProfile = { uid: 'b' }
  assert.equal(store.isBookmarked(8, true), true)
  assert.equal(store.isBookmarked(8), false)
})

test('PDF 立即排队，图片和合并更新同一行，发布失败后下一本继续', async (t) => {
  setActivePinia(createPinia())
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { enqueuePdf, updatePdf } = await load('pdfTasks')
  const rows = useStore().exportProgresses
  let finish
  const started = new Promise((resolve) => {
    t.mock.method(commands, 'exportComicPdf', (id, source, ids, split, uuid) => {
      assert.deepEqual([id, source, ids, split], [11, 'ExportDir', [99], false])
      resolve(uuid)
      return new Promise((done) => (finish = done))
    })
  })
  const second = t.mock.method(commands, 'exportPdfChapters', async () => ({ status: 'ok', data: null }))
  const firstJob = enqueuePdf({ id: 11, name: '本地' }, { source: 'ExportDir', ids: [99] })
  const secondJob = enqueuePdf({ id: 12, name: '其他', chapterInfos: [{}] }, { ids: [888] })
  assert.equal(rows.size, 2)
  const uuid = await started
  const [firstRow, secondRow] = Array.from(rows.values())
  assert.equal(secondRow.queued, true)
  assert.equal(second.mock.callCount(), 0)
  updatePdf(rows, { event: 'Images', data: { uuid, current: 3, total: 10 } })
  assert.ok(firstRow.percentage > 0 && firstRow.percentage < 100)
  updatePdf(rows, { event: 'CreateProgress', data: { uuid, current: 1 } })
  updatePdf(rows, { event: 'MergeStart', data: { uuid, total: 1 } })
  assert.equal(firstRow.state, 'Processing')
  assert.ok(firstRow.percentage < 100)
  finish({ status: 'error', error: { message: '写入失败' } })
  await Promise.all([firstJob, secondJob])
  assert.equal(firstRow.state, 'Error')
  assert.equal(firstRow.indicator, '写入失败')
  assert.equal(secondRow.state, 'End')
  assert.equal(secondRow.percentage, 100)
  assert.equal(second.mock.calls[0].arguments[2], secondRow.uuid)
  assert.equal(rows.size, 2)
})

test('小说设置容忍损坏的缓存，切换主题并保存字号和行距', async () => {
  const { useNovelAppearance } = await load('reader/novelAppearance')
  const key = 'novel:appearance:v1'
  data.set(key, '{"theme":"unknown","spacing":-1,"size":999}')
  const scope = effectScope()
  try {
    const reader = () => scope.run(() => useNovelAppearance(ref(), ref(true)))
    const first = reader()
    assert.deepEqual(first.appearance.value, { theme: 'black', size: 18, spacing: 1.9 })
    await first.updateAppearance({ theme: 'paper', size: 21, spacing: 2.1 })
    const reopened = reader()
    assert.deepEqual(reopened.appearance.value, { theme: 'paper', size: 21, spacing: 2.1 })
  } finally {
    scope.stop()
    data.delete(key)
  }
})

for (const [platform, size, buffered] of [['桌面', 40, true], ['移动', 15, false]]) {
  test(platform + '全站评论跳过重复批次，连续五批无新增暂停，手动继续并重试失败页', async (t) => {
    setActivePinia(createPinia())
    const { commands } = await load('bindings')
    const { useCommentFeed } = await load('comments/useCommentFeed')
    const scope = effectScope()
    const feed = scope.run(() => useCommentFeed(size, buffered))
    const calls = []
    const ok = (list) => ({ status: 'ok', data: { total: 1, list } })
    const item = (id) => ({ CID: String(id), AID: '1', content: 'test' })
    t.mock.method(commands, 'getComments', async (_, page) => {
      calls.push(page)
      if (page === 1) return ok([item(1), item(1)])
      if (page === 3) return ok([item(2)])
      if (page <= 8) return ok([item(1)])
      if (page === 9 && calls.length === 9) return { status: 'error', error: { code: 'test' } }
      return ok(page === 9 ? [item(3)] : [])
    })
    try {
      await feed.loadMore()
      assert.deepEqual(calls, [1, 2, 3, 4, 5, 6, 7, 8])
      assert.equal(feed.paused.value, true)
      assert.equal(feed.hasMore.value, true)
      assert.equal(feed.comments.value.length, 2)
      await feed.loadMore()
      assert.equal(feed.failed.value, true)
      assert.equal(feed.snapshot().page, 8)
      await feed.loadMore()
      assert.deepEqual(calls.slice(-3), [9, 9, 10])
      assert.equal(feed.hasMore.value, false)
      assert.deepEqual(feed.comments.value.map((item) => item.CID), ['1', '2', '3'])
    } finally {
      scope.stop()
    }
  })
}

test('桌面评论回放实测新增数，跨过第 19 到 21 页并保留末批缓冲', async (t) => {
  setActivePinia(createPinia())
  const { commands } = await load('bindings')
  const { useCommentFeed } = await load('comments/useCommentFeed')
  const scope = effectScope()
  const feed = scope.run(() => useCommentFeed(40, true))
  const fresh = [26, 22, 30, 25, 28, 25, 0, 3, 30]
  let id = 0
  t.mock.method(commands, 'getComments', async (_, page) => {
    const count = fresh[page - 1]
    const list = count === undefined ? [] : Array.from({ length: 30 }, (_, i) => ({
      CID: String(i < count ? ++id : 1), AID: '2', content: 'test',
    }))
    return { status: 'ok', data: { total: 5000, list } }
  })
  try {
    for (const displayed of [40, 80, 120, 160, 189]) {
      await feed.loadMore()
      assert.equal(feed.comments.value.length, displayed)
    }
    assert.equal(feed.hasMore.value, false)
  } finally {
    scope.stop()
  }
})

test('收藏标签只提交变化，部分成功后按服务端结果重试，不重复收藏', async (t) => {
  setActivePinia(createPinia())
  const { useStore } = await load('store')
  const { useTagLibrary } = await load('search/useFavoriteTags')
  const { commands } = await load('bindings')
  t.mock.method(commands, 'getFavoritesIndex', async () => null)
  const store = useStore()
  store.userProfile = { uid: '1' }
  const library = useTagLibrary()
  let remote = ['校园', '旅行', '日常']
  const fetch = t.mock.method(commands, 'getFavoriteTags', async () => ({ status: 'ok', data: [...remote] }))
  const writes = []
  t.mock.method(commands, 'updateFavoriteTags', async (tags, add) => {
    writes.push([tags, add])
    if (add) remote.push(tags[0])
    else remote = remote.filter(tag => !tags.includes(tag))
    return { status: 'ok', data: null }
  })
  await Promise.all([library.load(), library.load()])
  assert.equal(fetch.mock.callCount(), 1)
  assert.equal(await library.save(['校园', '音乐', '绘画'], ['旅行', '日常']), false)
  assert.deepEqual(library.tags, ['校园', '音乐'])
  assert.equal(await library.save(['音乐', '绘画'], ['旅行']), true)
  assert.deepEqual(writes, [[['旅行', '日常'], false], [['音乐', '绘画'], true], [['绘画'], true]])
  assert.deepEqual(library.tags, ['校园', '音乐', '绘画'])
})

test('切换账号取消旧的标签操作，延迟响应不会污染新账号', async (t) => {
  setActivePinia(createPinia())
  const { useStore } = await load('store')
  const { useTagLibrary } = await load('search/useFavoriteTags')
  const { commands } = await load('bindings')
  t.mock.method(commands, 'getFavoritesIndex', async () => null)
  const store = useStore()
  store.userProfile = { uid: 'a' }
  const library = useTagLibrary()
  t.mock.method(commands, 'getFavoriteTags', async () => ({status:'ok',data:[store.userProfile.uid]}))
  let finish
  const write = t.mock.method(commands, 'updateFavoriteTags', () => new Promise(resolve => { finish = resolve }))
  await library.load()
  library.panel = {kind:'picker',comicId:42}
  const saving = library.save(['new'], ['a'])
  store.userProfile = {uid:'b'}
  await library.load()
  finish({status:'ok',data:null})
  assert.equal(await saving, false)
  assert.equal(write.mock.callCount(), 1)
  assert.deepEqual(library.tags, ['b'])
  assert.equal(library.panel, undefined)
})
