import { ref } from 'vue'
import { LocalTag, commands } from './bindings.ts'
import { useTagCloudPaging } from './tagCloudPaging.ts'

export function useLocalTags() {
  const tags = ref<LocalTag[]>([])
  const tagPaging = useTagCloudPaging(tags)

  async function loadLocalTags() {
    tags.value = await commands.getLocalTagsAll()
  }

  return { tags, tagPaging, loadLocalTags }
}
