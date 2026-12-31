import { shallowRef, type Ref } from 'vue'
import { commands } from '../../bindings.ts'

/// 官方标签结果集最多翻多少页；翻不到结尾就说明不完整，不能拿来排除漫画
const OFFICIAL_TAG_MAX_PAGES = 12
/// 官方搜索每页条数
const OFFICIAL_PAGE_SIZE = 80

export function useOfficialTagSets(tagCheckCancelled: Readonly<Ref<boolean>>) {
  let generation = 0
  /// 官方标签结果集：tag -> { ids, complete }；complete=翻到了结尾，可以零请求排除漫画
  const officialTagSets = shallowRef<Map<string, { ids: Set<number>; complete: boolean }>>(new Map())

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

  function setOfficialTagSet(tag: string, ids: Set<number>, complete: boolean) {
    const next = new Map(officialTagSets.value)
    next.set(tag, { ids, complete })
    officialTagSets.value = next
  }

  /// 官方标签通道：按标签名搜官方，结果集能完整翻完时就能零请求排除「肯定没有这个标签」的漫画
  /// - 官方搜索按关键词命中（标题 / 作者 / 标签），结果集是「有这个标签」的超集，不在里面的可以排除
  /// - 只有翻到结尾（某页不满）才算完整；到页数上限、或一条结果都没有，都不用排除（宁可不加速也不错杀）
  async function resolveOfficialTagSets(tags: string[]) {
    const current = generation
    for (const tag of tags) {
      if (tagCheckCancelled.value) return
      if (officialTagSets.value.has(tag)) {
        continue
      }
      setOfficialTagSet(tag, new Set<number>(), false)

      const probe = await commands.search(tag, 1, 'Latest', null, null)
      if (generation !== current) return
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
        if (generation !== current) return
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

  function clearOfficialTagSets() {
    generation++
    officialTagSets.value = new Map()
  }

  return { clearOfficialTagSets, isExcludedByOfficial, resolveOfficialTagSets }
}
