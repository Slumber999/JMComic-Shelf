import assert from 'node:assert/strict'
import { after, beforeEach, test } from 'node:test'
import { createPinia, setActivePinia } from 'pinia'
import { createServer } from 'vite'
import { effectScope, ref } from 'vue'

const server = await createServer({
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
})
after(() => server.close())
globalThis.window = new EventTarget()
const saved = new Map()
globalThis.localStorage = {
  getItem: (key) => saved.get(key) ?? null,
  setItem: (key, value) => saved.set(key, value),
  removeItem: (key) => saved.delete(key),
}
const load = (path) => server.ssrLoadModule('/src/' + path + '.ts')
const { commands } = await load('bindings')
const { useStore } = await load('store')
const { useCommentFeed } = await load('comments/useCommentFeed')
const { clearFavoriteFolderCache, favoriteFolders, refreshFavoriteFolders, useFavoriteRequests } =
  await load('favoriteFolders')

beforeEach((t) => {
  setActivePinia(createPinia())
  clearFavoriteFolderCache()
  t.mock.method(commands, 'getFavoritesIndex', async () => null)
  useStore().userProfile = { uid: '1' }
})

test('标记通知已读只提交一次，成功立即消除红点，旧列表不能恢复红点', async (t) => {
  const { useNotifications } = await load('notifications/useNotifications')
  const state = useNotifications()
  t.mock.method(commands, 'getNotifications', async () => ({
    status: 'ok',
    data: { list: [{ id: 42, read: false }] },
  }))
  const mark = t.mock.method(commands, 'markNotificationRead', async () => ({ status: 'ok', data: null }))
  await state.refreshNotifications()
  assert.equal(state.hasUnreadNotification.value, true)
  const results = await Promise.all([state.markNotificationRead(), state.markNotificationRead()])
  assert.deepEqual(results, [true, false])
  assert.equal(mark.mock.callCount(), 1)
  assert.equal(mark.mock.calls[0].arguments[0], 42)
  assert.equal(state.hasUnreadNotification.value, false)
  await state.refreshNotifications()
  assert.equal(state.notification.value.read, true)
})

test('同一账号共享文件夹请求；切换账号后迟到的结果不能回写或清除新请求', async (t) => {
  const store = useStore()
  const pending = []
  t.mock.method(commands, 'getFavoriteFolders', () => new Promise((resolve) => pending.push(resolve)))
  const old = refreshFavoriteFolders()
  const duplicate = refreshFavoriteFolders()
  store.userProfile = { uid: '2' }
  const next = refreshFavoriteFolders()
  assert.equal(pending.length, 2)
  pending[0]({ status: 'ok', data: [{ FID: '7', name: 'old' }] })
  await Promise.all([old, duplicate])
  assert.deepEqual(favoriteFolders.value, [])
  const duplicateNext = refreshFavoriteFolders()
  assert.equal(pending.length, 2)
  pending[1]({ status: 'ok', data: [{ FID: '8', name: 'new' }] })
  await Promise.all([next, duplicateNext])
  assert.equal(favoriteFolders.value[0].name, 'new')
  assert.equal(JSON.parse(saved.get('favorites:folderCache')).uid, '2')
})

test('分页与标签请求互不覆盖，来回切换文件夹、切号和卸载都使旧请求失效', () => {
  const scope = effectScope()
  const folder = ref(0)
  const request = scope.run(() => useFavoriteRequests(() => folder.value))
  const previous = request('list')
  const index = request('index')
  const latest = request('list')
  assert.equal(previous(), false)
  assert.equal(latest(), true)
  assert.equal(index(), true)
  folder.value = 1
  folder.value = 0
  assert.equal(latest(), false)
  assert.equal(index(), false)
  const tags = request('tags')
  useStore().userProfile = { uid: '2' }
  assert.equal(tags(), false)
  const fresh = request('list')
  scope.stop()
  assert.equal(fresh(), false)
})

for (const buffered of [true, false]) {
  test((buffered ? '桌面切号' : '移动退出登录') + '后离开我的评论，丢弃旧账号的下一页', async (t) => {
    const store = useStore()
    const scope = effectScope()
    t.after(() => scope.stop())
    const feed = scope.run(() => useCommentFeed(1, buffered))
    const result = (CID) => ({ status: 'ok', data: { total: 3, list: [{ CID, AID: '1', content: 'test' }] } })
    let finish
    t.mock.method(commands, 'getMyComments', (_, page) =>
      page === 1 ? Promise.resolve(result('first')) : new Promise((resolve) => (finish = resolve)),
    )
    const publicFeed = t.mock.method(commands, 'getComments', async () => result('public'))
    feed.myMode.value = true
    await feed.refresh()
    const old = feed.loadMore()
    store.userProfile = buffered ? { uid: '2' } : undefined
    assert.equal(feed.myMode.value, false)
    assert.equal(feed.comments.value.length, 0)
    finish(result('late'))
    await old
    assert.equal(publicFeed.mock.calls[0].arguments[1], 1)
    assert.deepEqual(feed.comments.value.map((item) => item.CID), ['public'])
  })
}
