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

for (const [platform, size, buffered] of [
  ['桌面', 40, true],
  ['移动', 15, false],
]) {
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
      assert.deepEqual(
        feed.comments.value.map((item) => item.CID),
        ['1', '2', '3'],
      )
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
    const list =
      count === undefined
        ? []
        : Array.from({ length: 30 }, (_, i) => ({
            CID: String(i < count ? ++id : 1),
            AID: '2',
            content: 'test',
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
    else remote = remote.filter((tag) => !tags.includes(tag))
    return { status: 'ok', data: null }
  })
  await Promise.all([library.load(), library.load()])
  assert.equal(fetch.mock.callCount(), 1)
  assert.equal(await library.save(['校园', '音乐', '绘画'], ['旅行', '日常']), false)
  assert.deepEqual(library.tags, ['校园', '音乐'])
  assert.equal(await library.save(['音乐', '绘画'], ['旅行']), true)
  assert.deepEqual(writes, [
    [['旅行', '日常'], false],
    [['音乐', '绘画'], true],
    [['绘画'], true],
  ])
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
  t.mock.method(commands, 'getFavoriteTags', async () => ({ status: 'ok', data: [store.userProfile.uid] }))
  let finish
  const write = t.mock.method(
    commands,
    'updateFavoriteTags',
    () =>
      new Promise((resolve) => {
        finish = resolve
      }),
  )
  await library.load()
  library.panel = { kind: 'picker', comicId: 42 }
  const saving = library.save(['new'], ['a'])
  store.userProfile = { uid: 'b' }
  await library.load()
  finish({ status: 'ok', data: null })
  assert.equal(await saving, false)
  assert.equal(write.mock.callCount(), 1)
  assert.deepEqual(library.tags, ['b'])
  assert.equal(library.panel, undefined)
})

test('章节响应乱序和关闭时，只有当前请求能提交页数、切图参数和加载状态', async (t) => {
  const { commands } = await load('bindings')
  const { useChapterLoader } = await load('reader/useChapterLoader')
  const pending = new Map()
  t.mock.method(commands, 'readerPageBlockNums', (token) => new Promise((resolve) => pending.set(token, resolve)))
  const loader = useChapterLoader(assert.fail)
  const chapter = (token) => ({ online: true, pageCount: 1, token })
  const first = loader.loadChapter(chapter(1))
  const second = loader.loadChapter(chapter(2))
  pending.get(1)({ status: 'ok', data: [4] })
  assert.equal(await first, false)
  assert.equal(loader.preparing.value, true)
  assert.deepEqual(loader.blockNums.value, [])
  pending.get(2)({ status: 'ok', data: [6] })
  assert.equal(await second, true)
  assert.deepEqual(loader.blockNums.value, [6])
  const third = loader.loadChapter(chapter(3))
  loader.cancelChapter()
  pending.get(3)({ status: 'ok', data: [8] })
  assert.equal(await third, false)
  assert.deepEqual(loader.blockNums.value, [])
  assert.equal(loader.chapterFailed.value, false)
  assert.equal(loader.preparing.value, false)
})

test('准备章节失败或切图参数不全不推进阅读，重试成功及离线章节可读', async (t) => {
  const { commands } = await load('bindings')
  const { useChapterLoader } = await load('reader/useChapterLoader')
  let attempt = 0
  const prepare = t.mock.method(commands, 'prepareReaderChapter', async () => ({
    status: 'ok',
    data: ++attempt === 1 ? 0 : 2,
  }))
  const blocks = t.mock.method(commands, 'readerPageBlockNums', async () => ({
    status: 'ok',
    data: attempt === 2 ? [4] : [4, 8],
  }))
  const loader = useChapterLoader(assert.fail, 0)
  const chapter = { online: true, pageCount: 0, token: 1 }
  assert.equal(await loader.loadChapter(chapter), false)
  assert.equal(chapter.pageCount, 0)
  assert.equal(loader.chapterFailed.value, true)
  assert.equal(prepare.mock.callCount(), 2)
  assert.equal(await loader.loadChapter(chapter), true)
  assert.equal(chapter.pageCount, 2)
  assert.deepEqual(loader.blockNums.value, [4, 8])
  assert.equal(loader.chapterFailed.value, false)
  assert.equal(await loader.loadChapter({ online: false, pageCount: 2, token: 2 }), true)
  assert.deepEqual(loader.blockNums.value, [])
  assert.equal(blocks.mock.callCount(), 2)
})

test('同一页反复进入预绘范围只绘制一次，切换图片或画布被释放后重绘', async () => {
  const { drawPageBlocks, isPageDrawn } = await load('reader/pageBlocks')
  let draws = 0
  const image = { naturalWidth: 40, naturalHeight: 21, src: 'a' }
  const canvas = { getContext: () => ({ drawImage: () => draws++ }) }
  assert.equal(isPageDrawn(image, canvas, 2), false)
  for (let i = 0; i < 5; i++) assert.equal(drawPageBlocks(image, canvas, 2), true)
  assert.equal(draws, 2)
  image.src = 'b'
  assert.equal(isPageDrawn(image, canvas, 2), false)
  drawPageBlocks(image, canvas, 2)
  canvas.width = 0
  drawPageBlocks(image, canvas, 2)
  assert.equal(draws, 6)
})

test('小说搜索只提交最新响应，重试保留关键词，清空和离开后旧结果无效', async (t) => {
  const { commands } = await load('bindings')
  const { useNovelList } = await load('panes/useNovelList')
  const pending = []
  const ok = (name) => ({ status: 'ok', data: { list: [{ name }], total: 1 } })
  t.mock.method(commands, 'searchNovels', (query) => new Promise((resolve) => pending.push({ query, resolve })))
  t.mock.method(commands, 'getNovelList', async () => ok('首页'))
  const scope = effectScope()
  const list = scope.run(() => useNovelList())
  list.keyword.value = '旧'
  const first = list.search()
  list.keyword.value = '新'
  const second = list.search()
  pending[0].resolve(ok('旧'))
  assert.equal(await first, false)
  assert.equal(list.loading.value, true)
  pending[1].resolve(ok('新'))
  assert.equal(await second, true)
  list.keyword.value = '未提交'
  const refresh = list.refresh()
  assert.equal(pending[2].query, '新')
  await list.clearSearch()
  pending[2].resolve(ok('新'))
  assert.equal(await refresh, false)
  assert.equal(list.novels.value[0].name, '首页')
  list.keyword.value = '退出'
  const last = list.search()
  scope.stop()
  pending[3].resolve(ok('退出'))
  assert.equal(await last, false)
  assert.equal(list.novels.value[0].name, '首页')
})

test('立体书架仅预取焦点附近，循环边界不重复，少量藏书不绕回', async () => {
  const { coverWindow } = await load('mobile/components/shelf/geometry')
  const books = Array.from({ length: 10000 }, (_, id) => ({ id }))
  const window = coverWindow(books, 0, 16, true)
  assert.equal(window.size, 33)
  assert.deepEqual([...window.keys()].slice(0, 5), [0, 1, 9999, 2, 9998])
  assert.deepEqual([...coverWindow(books.slice(0, 4), 0, 2, false).keys()], [0, 1, 2])
  assert.equal(coverWindow(books.slice(0, 12), -3, 16, true).size, 12)
  assert.equal(coverWindow([], 0, 16, true).size, 0)
})

test('主页面保留全部入口，阅读器允许隐藏全部按钮，分类忽略无效项并追加新项', async () => {
  const { arrange, defaults } = await load('mobile/layoutPreferences')
  const layout = {
    pages: { order: ['settings', 'settings', 'gone'], hidden: ['search'] },
    readerRail: { order: [], hidden: ['catalog', 'comments', 'prev', 'next'] },
    readerTools: { order: [], hidden: ['back', 'hand', 'favorite'] },
    categories: { order: ['b', 'gone', 'a'], hidden: ['a', 'gone'] },
  }
  assert.deepEqual(arrange('pages', layout).visible, ['settings', ...defaults.pages.slice(0, 4)])
  assert.deepEqual(arrange('readerRail', layout).visible, [])
  assert.deepEqual(arrange('readerTools', layout).visible, [])
  assert.deepEqual(arrange('categories', layout, ['a', 'b', 'c']).visible, ['b', 'c'])
})

test('布局草稿独立于已保存设置，保存失败不改变运行中的顺序', async () => {
  const { saveLayout, layoutDraft, visibleItems } = await load('mobile/layoutPreferences')
  const original = layoutDraft()
  const setItem = localStorage.setItem
  try {
    saveLayout({ categories: { order: ['b', 'a'], hidden: ['a'] } })
    const draft = layoutDraft()
    draft.categories.hidden.push('b')
    assert.deepEqual(visibleItems('categories', ['a', 'b']), ['b'])
    localStorage.setItem = () => {
      throw new Error('full')
    }
    assert.throws(() => saveLayout(draft), /full/)
    assert.deepEqual(visibleItems('categories', ['a', 'b']), ['b'])
  } finally {
    localStorage.setItem = setItem
    saveLayout(original)
  }
})

test('返回和目录跨栏后仍可隐藏和恢复', async () => {
  const { readerRows, moveReaderItem, arrange, divider } = await load('mobile/layoutPreferences')
  const layout = { readerRail: { order: [], hidden: ['comments'] } }
  for (const id of ['prev', 'catalog', 'next']) moveReaderItem(layout, id, readerRows(layout).visible.length - 1)
  assert.deepEqual(arrange('readerRail', layout).visible, [])
  assert.deepEqual(arrange('readerRail', layout).hidden, ['comments'])
  assert.deepEqual(arrange('readerTools', layout).visible, ['back', 'favorite', 'hand', 'prev', 'catalog', 'next'])
  layout.readerTools.hidden.push('catalog')
  assert.deepEqual(arrange('readerTools', layout).hidden, ['catalog'])
  for (const id of [...arrange('readerTools', layout).visible]) moveReaderItem(layout, id, 0)
  layout.readerRail.hidden.push('back')
  assert.deepEqual(arrange('readerTools', layout).visible, [])
  assert.deepEqual(readerRows(layout).visible, ['next', 'prev', 'hand', 'favorite', divider])
  assert.deepEqual(readerRows(layout).hidden, ['comments', 'back', 'catalog'])
  layout.readerRail.hidden = ['comments']
  layout.readerTools.hidden = []
  assert.deepEqual(readerRows(layout).visible, ['next', 'prev', 'hand', 'favorite', 'back', divider, 'catalog'])
})

test('滚动锚点保留缩放后的页内位置，切章后旧锚点失效', async () => {
  const { captureAnchor } = await load('reader/scrollAnchor')
  const container = { scrollTop: 1000, clientHeight: 500 }
  const layer = { children: [] }
  const page = {
    offsetTop: 500,
    offsetHeight: 400,
    dataset: { pageIndex: '1' },
    parentElement: layer,
    isConnected: true,
  }
  layer.children.push({ offsetTop: 0 }, page)
  const restore = captureAnchor(container, layer, 2, -200)
  page.offsetTop = 730
  page.offsetHeight = 600
  restore()
  assert.equal(container.scrollTop, 1660)
  page.isConnected = false
  container.scrollTop = 0
  restore()
  assert.equal(container.scrollTop, 0)
})

test('搜索首页默认隐藏个人记录，允许排序、隐藏和恢复', async () => {
  const { arrange } = await load('mobile/layoutPreferences')
  assert.deepEqual(arrange('home', {}).visible, ['officialTags', 'savedTags', 'localTags'])
  const layout = { home: { order: ['recent', 'history', 'savedTags'], hidden: ['officialTags', 'history'] } }
  assert.deepEqual(arrange('home', layout).visible, ['recent', 'savedTags', 'localTags'])
  layout.home.hidden = []
  assert.deepEqual(arrange('home', layout).visible, ['recent', 'history', 'savedTags', 'officialTags', 'localTags'])
})

test('PDF 分章中断后只继续剩余章节，排队任务允许直接取消', async (t) => {
  setActivePinia(createPinia())
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { enqueuePdf, updatePdf, resumePdf, pausePdf, deletePdf } = await load('pdfTasks')
  const rows = useStore().exportProgresses
  const calls = []
  let interrupt, started
  const ready = new Promise((resolve) => {
    started = resolve
  })
  t.mock.method(commands, 'interruptPdf', async () => {
    interrupt({ status: 'error', error: { message: 'stopped' } })
    return true
  })
  t.mock.method(commands, 'exportComicPdf', async (id, source, ids, split, uuid) => {
    calls.push([...ids])
    if (calls.length > 1) return { status: 'ok', data: ['chapter.pdf'] }
    updatePdf(rows, { event: 'CreateStart', data: { uuid, total: 2, comicTitle: 'book' } })
    updatePdf(rows, { event: 'SplitPlan', data: { uuid, chapterIds: [40, 30] } })
    updatePdf(rows, { event: 'CreateProgress', data: { uuid, current: 1 } })
    started(uuid)
    return new Promise((resolve) => {
      interrupt = resolve
    })
  })
  const opts = { ids: [30, 40], source: 'ExportDir', split: true }
  const first = enqueuePdf({ id: 20, name: 'book' }, opts)
  const second = enqueuePdf({ id: 21, name: 'other' }, opts)
  const uuid = await ready
  pausePdf(uuid)
  assert.equal(rows.get(uuid).state, 'Paused')
  const other = Array.from(rows.keys()).find((id) => id !== uuid)
  deletePdf(other)
  assert.equal((await second).error.code, 'pdf_cancelled')
  assert.deepEqual(JSON.parse(data.get('pdf:queue:v1')).find((plan) => plan.uuid === uuid).remaining, [30])
  resumePdf(uuid)
  assert.equal((await first).status, 'ok')
  assert.deepEqual(calls, [[30, 40], [30]])
  assert.equal(rows.get(uuid).state, 'End')
})

test('重启后 PDF 任务保持暂停，恢复时沿用来源、分章方式和已发布进度', async (t) => {
  setActivePinia(createPinia())
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  const { restorePdfTasks, resumePdf } = await server.ssrLoadModule('/src/pdfTasks.ts?restart')
  const plan = {
    id: 31,
    uuid: 'pdf-300-2',
    name: '恢复测试',
    source: 'ExportDir',
    split: true,
    ids: [1, 5],
    remaining: [5],
    total: 2,
    current: 1,
  }
  data.set('pdf:queue:v1', JSON.stringify([null, plan]))
  const publish = t.mock.method(commands, 'exportComicPdf', async () => ({ status: 'ok', data: ['done.pdf'] }))
  restorePdfTasks()
  const row = useStore().exportProgresses.get(plan.uuid)
  assert.equal(row.state, 'Paused')
  assert.equal(row.percentage, 50)
  assert.equal(publish.mock.callCount(), 0)
  resumePdf(plan.uuid)
  await new Promise((resolve) => setImmediate(resolve))
  assert.deepEqual(publish.mock.calls[0].arguments, [31, 'ExportDir', [5], true, plan.uuid])
  assert.equal(row.state, 'End')
  assert.deepEqual(JSON.parse(data.get('pdf:queue:v1')), [])
})

test('分组撤销恢复顺序和元数据，保留之后加入的漫画', async () => {
  const { useFavoriteGroups } = await load('mobile/useFavoriteGroups')
  const api = useFavoriteGroups()
  const group = api.createFavoriteGroup('撤销测试', [4, 8, 9], { 8: { name: '八', author: '甲' } })
  const undo = api.removeMembersWithUndo(group.id, [8])
  api.addComicsToGroup(group.id, [12])
  assert.equal(undo(), true)
  assert.deepEqual(api.findFavoriteGroup(group.id).comicIds, [4, 8, 9, 12])
  assert.equal(api.findFavoriteGroup(group.id).meta[8].name, '八')
  const restore = api.removeGroupWithUndo(group.id)
  assert.equal(restore(), true)
  assert.equal(restore(), false)
  api.deleteFavoriteGroup(group.id)
})

test('收藏标签按单个作者显示，去重并保留只有作者的漫画', async () => {
  const { tagPickerGroups } = await load('search/useFavoriteTags')
  assert.deepEqual(tagPickerGroups(['甲／乙', '甲，丙'], ['乙', ' 日常 ', '日常']).map(group => group.items), [
    ['甲', '乙', '丙'],
    ['日常'],
  ])
  assert.deepEqual(tagPickerGroups('甲 / 乙', []).map(group => group.items), [['甲', '乙']])
  assert.deepEqual(tagPickerGroups([], ['校园']).map(group => group.items), [['校园']])
  assert.deepEqual(tagPickerGroups([], []), [])
})

test('阅读器允许多个独立空白块，跨栏后可保存、删除，默认布局保持不变', async () => {
  const { addReaderSpacer, removeReaderSpacer, moveReaderItem, readerRows, saveLayout, layoutDraft, visibleItems } =
    await load('mobile/layoutPreferences')
  const original = layoutDraft()
  const layout = {}
  try {
    const first = addReaderSpacer(layout)
    const second = addReaderSpacer(layout)
    assert.notEqual(first, second)
    moveReaderItem(layout, first, readerRows(layout).visible.length - 1)
    saveLayout(layout)
    assert.deepEqual(visibleItems('readerTools'), ['back', 'favorite', 'hand', first])
    assert.deepEqual(visibleItems('readerRail'), ['prev', 'catalog', 'comments', 'next', second])
    const edited = layoutDraft()
    removeReaderSpacer(edited, first)
    removeReaderSpacer(edited, second)
    assert.deepEqual(readerRows(edited), readerRows({}))
  } finally {
    saveLayout(original)
  }
})

test('移动端分类先显示缓存，强制刷新后较早的请求不能覆盖新数据', async (t) => {
  const { useOfficialCategories } = await load('mobile/search/useOfficialCategories')
  const { commands } = await load('bindings')
  const { useStore } = await load('store')
  setActivePinia(createPinia())
  const store = useStore()
  const key = 'search:tagsCache'
  const blocks = (tag) => [{ title: '主题', content: [tag] }]
  data.set(key, JSON.stringify({ savedAt: 1, data: blocks('缓存') }))
  t.after(() => data.delete(key))
  const pending = []
  t.mock.method(commands, 'getCategories', () => new Promise(resolve => pending.push(resolve)))
  const { isOfficialCacheStale, loadOfficialTags } = useOfficialCategories()
  assert.equal(isOfficialCacheStale(), true)
  assert.deepEqual(store.categoryResp.blocks, blocks('缓存'))
  const first = loadOfficialTags()
  const duplicate = loadOfficialTags()
  const refresh = loadOfficialTags(true)
  assert.equal(pending.length, 2)
  pending[1]({ status: 'ok', data: { categories: [], blocks: blocks('新') } })
  await refresh
  pending[0]({ status: 'ok', data: { categories: [], blocks: blocks('旧') } })
  await Promise.all([first, duplicate])
  assert.equal(isOfficialCacheStale(), false)
  assert.deepEqual(store.categoryResp.blocks, blocks('新'))
  assert.deepEqual(JSON.parse(data.get(key)).data, blocks('新'))
})

test('桌面收藏只用完整的标签结果排除漫画，清空后忽略在途结果', async (t) => {
  const { useOfficialTagSets } = await load('panes/favorite/useOfficialTagSets')
  const { commands } = await load('bindings')
  const { resolveOfficialTagSets, isExcludedByOfficial, clearOfficialTagSets } = useOfficialTagSets(ref(false))
  const result = (total) => ({ status: 'ok', data: { SearchResult: { content: [{ id: 1 }], total } } })
  const search = t.mock.method(commands, 'search', async (tag) => result(tag === '热门' ? 5000 : 1))
  await resolveOfficialTagSets(['热门', '日常'])
  assert.equal(isExcludedByOfficial(2, ['热门']), false)
  assert.equal(isExcludedByOfficial(2, ['日常']), true)
  assert.equal(isExcludedByOfficial(1, ['日常']), false)
  let finish
  search.mock.mockImplementationOnce(() => new Promise(resolve => { finish = resolve }))
  const pending = resolveOfficialTagSets(['校园'])
  clearOfficialTagSets()
  finish(result(1))
  await pending
  assert.equal(isExcludedByOfficial(2, ['日常', '校园']), false)
})

test('移动端切换搜索模式、清空和退出时，旧请求不能覆盖当前列表或打开详情', async (t) => {
  const { useSearchResults } = await load('mobile/search/useSearchResults')
  const { commands } = await load('bindings')
  let filters = { mode: 'search', query: '123', sort: 'Latest' }
  const pending = []
  const opened = []
  const errors = []
  t.mock.method(commands, 'search', () => new Promise(resolve => pending.push(resolve)))
  t.mock.method(commands, 'getSerialization', async () => ({
    status: 'ok',
    data: { list: [{ id: 2, name: '连载', author: '作者', is_favorite: true }], total: 45 },
  }))
  const list = useSearchResults({
    criteria: () => filters,
    onComic: comic => opened.push(comic.id),
    onFailure: (...args) => errors.push(args),
    onCardsReady() {},
  })
  const directHit = { status: 'ok', data: { Comic: { id: 123 } } }
  const old = list.load(1)
  filters = { mode: 'weekly', weeklyType: 'all', weeklyDate: 2 }
  await list.load(2)
  pending.shift()(directHit)
  await old
  assert.equal(list.page.value, 2)
  assert.equal(list.total.value, 45)
  assert.equal(list.results.value[0].isFavorite, true)
  filters = { mode: 'search', query: '123', sort: 'Latest' }
  for (const reset of [list.clearResults, list.invalidate]) {
    const request = list.load(1)
    reset()
    pending.shift()(directHit)
    await request
    assert.deepEqual(list.results.value, [])
    assert.equal(list.loading.value, false)
  }
  assert.deepEqual(opened, [])
  const current = list.load(1)
  pending.shift()(directHit)
  await current
  assert.deepEqual(opened, [123])
  assert.deepEqual(errors, [])
})

test('移动端切图仅预绘当前页前后两页，翻页模式只查找当前阅读器的画布', async () => {
  const { usePageCanvas } = await load('mobile/reader/usePageCanvas')
  const scope = effectScope()
  const queries = []
  const container = { querySelector(selector) { queries.push(selector); return null } }
  const pageIndex = ref(0)
  const readingMode = ref('scroll')
  const canvas = scope.run(() => usePageCanvas({
    readingMode, pageIndex, scrollContainer: ref(container), pagedImage: ref(),
    pageCount: ref(30), blockNums: ref(Array(30).fill(5)),
  }))
  try {
    pageIndex.value = 12
    await nextTick()
    await nextTick()
    assert.deepEqual(queries, [10, 11, 12, 13, 14].map(i => `[data-page-index="${i}"]`))
    assert.equal(canvas.canvasNeeded(22), true)
    assert.equal(canvas.canvasNeeded(23), false)
    readingMode.value = 'paged'
    assert.equal(await canvas.canvasPngBase64(12), undefined)
    assert.equal(queries.at(-1), '.paged-canvas')
  } finally {
    scope.stop()
  }
})
