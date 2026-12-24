import { ref, watch } from 'vue'
import { useMessage } from 'naive-ui'
import { useI18n } from '../i18n.ts'
import { useTagLibrary } from './useFavoriteTags.ts'

export function useTagManagement() {
  const library = useTagLibrary()
  const editingTags = ref(false)
  const message = useMessage()
  const { t } = useI18n()
  watch(
    () => library.tags,
    (tags) => {
      if (!tags.length) editingTags.value = false
    },
  )
  async function removeFavoriteTag(tag: string) {
    if (library.saving) return
    if (!library.loaded && !(await library.load())) return message.warning(t('tagPicker.loadFailed'))
    if (!(await library.save([], [tag]))) message.warning(t('tagPicker.failed'))
  }
  return { editingTags, removeFavoriteTag, library }
}
