import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { commands, type Comment } from '../bindings.ts'
import { filterComments, useCommentKeywords } from '../commentBlock.ts'
import { useStore } from '../store.ts'

const DUPLICATE_LIMIT = 5
// 关键词过滤掉几乎所有内容时，也要给单次操作设上限。
const MAX_BATCHES = 10

export interface CommentFeedSnapshot {
  raw: Comment[]
  page: number
  total: number
  finished: boolean
  paused: boolean
}

export function useCommentFeed(batchSize: number, buffered: boolean, cache?: CommentFeedSnapshot) {
  const store = useStore()
  const { keywords, blockHighFreq } = useCommentKeywords()
  const raw = shallowRef<Comment[]>(cache?.raw ?? [])
  const total = ref(cache?.total ?? 0)
  const finished = ref(cache?.finished ?? false)
  const paused = ref(cache?.paused ?? false)
  const myMode = ref(false)
  const loading = ref(false)
  const failed = ref(false)
  const limit = ref(raw.value.length)
  let page = cache?.page ?? 0
  let generation = 0
  onScopeDispose(() => {
    generation++
  })

  const filter = (items: Comment[]) =>
    filterComments(
      items.filter((item) => Number(item.AID) > 0),
      keywords.value,
      blockHighFreq.value,
    )
  const filtered = computed(() => filter(raw.value))
  const blockedCount = computed(() => filtered.value.blocked)
  const comments = computed(() => (buffered ? filtered.value.comments.slice(0, limit.value) : filtered.value.comments))
  const hasMore = computed(() => !finished.value || comments.value.length < filtered.value.comments.length)

  async function loadMore() {
    if (loading.value || !hasMore.value) return
    const request = generation
    const uid = myMode.value ? Number(store.userProfile?.uid ?? 0) : undefined
    const target = comments.value.length + batchSize
    let available = filtered.value.comments.length
    let duplicates = 0
    let batches = 0
    const seen = new Set(raw.value.map((item) => item.CID))
    loading.value = true
    failed.value = paused.value = false
    try {
      while (available < target && !finished.value) {
        const next = page + 1
        const result =
          uid === undefined ? await commands.getComments(null, next, null) : await commands.getMyComments(uid, next)
        if (request !== generation) return
        if (result.status === 'error') {
          console.error(result.error)
          failed.value = true
          break
        }

        // 只在整批成功后推进页码。全站 total 是服务端给的参考值，不能用来推断最后一页。
        batches++
        page = next
        const list = result.data.list ?? []
        total.value = Math.max(total.value, result.data.total ?? 0)
        if (!list.length) {
          finished.value = true
          break
        }
        const fresh: Comment[] = []
        for (const item of list) {
          if (seen.has(item.CID)) continue
          seen.add(item.CID)
          fresh.push(item)
        }
        if (!fresh.length) {
          if (++duplicates >= DUPLICATE_LIMIT || batches >= MAX_BATCHES) {
            paused.value = true
            break
          }
          continue
        }

        duplicates = 0
        raw.value = raw.value.concat(fresh)
        total.value = Math.max(total.value, raw.value.length)
        available += filter(fresh).comments.length
        if (uid !== undefined && result.data.total && seen.size >= result.data.total) {
          finished.value = true
        } else if (batches >= MAX_BATCHES && available < target) {
          paused.value = true
          break
        }
      }
    } catch (error) {
      if (request === generation) {
        console.error(error)
        failed.value = true
      }
    } finally {
      if (request === generation) {
        limit.value = Math.min(target, available)
        loading.value = false
      }
    }
  }

  function refresh() {
    generation++
    page = limit.value = total.value = 0
    raw.value = []
    finished.value = loading.value = false
    return loadMore()
  }

  watch(
    () => store.userProfile?.uid,
    () => {
      if (!myMode.value) return
      myMode.value = false
      void refresh()
    },
    { flush: 'sync' },
  )

  function snapshot(): CommentFeedSnapshot {
    return { raw: raw.value, page, total: total.value, finished: finished.value, paused: paused.value }
  }

  return { comments, blockedCount, total, loading, failed, paused, hasMore, myMode, loadMore, refresh, snapshot }
}
