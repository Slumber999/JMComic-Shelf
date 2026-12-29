import { onScopeDispose, ref, shallowRef } from 'vue'
import { commands, type NovelMeta } from '../bindings.ts'
import { showError } from '../errors.ts'

export function useNovelList(onLoaded?: () => void) {
  const keyword = ref('')
  const activeQuery = ref('')
  const novels = shallowRef<NovelMeta[]>([])
  const total = ref(0)
  const loading = ref(false)
  const failed = ref(false)
  let sequence = 0
  let submitted = ''
  onScopeDispose(() => { sequence++ })

  async function search() {
    const id = ++sequence
    const query = keyword.value.trim()
    submitted = query
    loading.value = true
    failed.value = false
    try {
      const result = await (query ? commands.searchNovels(query) : commands.getNovelList('mr', 1))
      if (id !== sequence) return false
      if (result.status === 'error') {
        failed.value = true
        showError(result.error)
        return false
      }
      novels.value = result.data.list ?? []
      total.value = result.data.total
      activeQuery.value = query
      onLoaded?.()
      return true
    } catch (error) {
      if (id === sequence) {
        failed.value = true
        console.error(error)
      }
      return false
    } finally {
      if (id === sequence) loading.value = false
    }
  }

  function refresh() {
    keyword.value = submitted
    return search()
  }

  function clearSearch() {
    keyword.value = ''
    return search()
  }

  return { keyword, activeQuery, novels, total, loading, failed, search, refresh, clearSearch }
}
