import { computed, ref, shallowRef, watch } from 'vue'
import { defineStore, storeToRefs } from 'pinia'
import { splitAuthorNames } from '../authorNames.ts'
import { commands } from '../bindings.ts'
import { useStore } from '../store.ts'

export type TagPanel =
  | { kind: 'picker'; comicId: number; tags?: string[]; author?: string | string[] }
  | { kind: 'quick'; tag: string; x: number; y: number }

export const cleanTags = (tags: string[]) => [...new Set(tags.map((tag) => tag.trim()).filter(Boolean))]

export function tagPickerGroups(author: string | string[], tags: string[]) {
  const authors = splitAuthorNames(author)
  const topics = cleanTags(tags).filter(tag => !authors.includes(tag))
  return [
    { label: 'tagPicker.authors', items: authors },
    { label: 'mobile.tagsEntry', items: topics },
  ].filter(group => group.items.length)
}

export const useTagLibrary = defineStore('favorite-tags', () => {
  const store = useStore()
  const uid = computed(() => store.userProfile?.uid)
  const tags = shallowRef<string[]>([])
  const loaded = ref(false)
  const saving = ref(false)
  const panel = shallowRef<TagPanel>()
  let generation = 0
  let pending: Promise<boolean> | undefined

  watch(
    uid,
    () => {
      generation++
      pending = undefined
      tags.value = []
      loaded.value = saving.value = false
      panel.value = undefined
    },
    { flush: 'sync' },
  )

  function load(force = false): Promise<boolean> {
    if (!uid.value) return Promise.resolve(false)
    if (pending) return pending
    if (loaded.value && !force) return Promise.resolve(true)
    const session = generation
    pending = commands
      .getFavoriteTags()
      .then((result) => {
        if (session !== generation || result.status !== 'ok') return false
        tags.value = cleanTags(result.data)
        loaded.value = true
        return true
      })
      .catch(() => false)
      .finally(() => {
        if (session === generation) pending = undefined
      })
    return pending
  }

  // 只提交本次编辑过的标签；移除优先，给新增标签腾出名额。
  async function save(add: string[], remove: string[]) {
    if (!uid.value || !loaded.value || saving.value) return false
    const session = generation
    saving.value = true
    try {
      if (pending) await pending
      if (session !== generation) return false
      for (const [adding, list] of [
        [false, remove],
        [true, add],
      ] as const) {
        const changes = cleanTags(list).filter((tag) => tags.value.includes(tag) !== adding)
        if (!changes.length) continue
        const result = await commands.updateFavoriteTags(changes, adding).catch(() => undefined)
        if (session !== generation) return false
        if (result?.status === 'ok') {
          tags.value = adding ? [...changes, ...tags.value] : tags.value.filter((tag) => !changes.includes(tag))
        }
      }
      if (pending) await pending
      if (session !== generation) return false
      const verified = await load(true)
      if (session !== generation) return false
      try {
        localStorage.setItem('favoriteTags:changed', String(Date.now()))
      } catch {
        /* 仅用于跨窗口刷新 */
      }
      if (!verified) loaded.value = false
      return (
        verified && add.every((tag) => tags.value.includes(tag)) && remove.every((tag) => !tags.value.includes(tag))
      )
    } finally {
      if (session === generation) saving.value = false
    }
  }

  function openQuick(tag: string, event: MouseEvent) {
    event.preventDefault()
    event.stopPropagation()
    panel.value = { kind: 'quick', tag, x: event.clientX, y: event.clientY }
  }

  return { tags, uid, loaded, saving, panel, load, save, openQuick }
})

export function useFavoriteTags(visible: () => boolean) {
  const library = useTagLibrary()
  watch(
    [() => library.uid, visible],
    ([uid, open]) => {
      if (uid && open) void library.load()
    },
    { immediate: true },
  )
  return storeToRefs(library).tags
}
