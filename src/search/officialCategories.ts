import { commands, type CategoryResp } from '../bindings.ts'
import { showError } from '../errors.ts'

const MAX_AGE = 30 * 24 * 60 * 60 * 1000

function valid(data: CategoryResp) {
  return (
    Array.isArray(data?.blocks) &&
    data.blocks.some((block) => block?.content?.length) &&
    data.blocks.every(
      (block) =>
        typeof block?.title === 'string' &&
        Array.isArray(block.content) &&
        block.content.every((tag) => typeof tag === 'string'),
    ) &&
    Array.isArray(data.categories) &&
    data.categories.every(
      (category) =>
        Number.isFinite(category?.id) &&
        typeof category.name === 'string' &&
        typeof category.slug === 'string' &&
        Array.isArray(category.subCategories) &&
        category.subCategories.every(
          (sub) => Number.isFinite(sub?.cid) && typeof sub.name === 'string' && typeof sub.slug === 'string',
        ),
    )
  )
}

// 只持久化公共分类和标签。账号收藏标签由 useFavoriteTags 单独加载。
export async function loadOfficialCategories(language: string, apply: (data: CategoryResp) => void) {
  const key = 'desktop:categories:v1:' + language
  let cached = false
  try {
    const entry = JSON.parse(localStorage.getItem(key) ?? 'null')
    if (valid(entry?.data)) {
      cached = true
      apply(entry.data)
      const age = Date.now() - entry.savedAt
      if (age >= 0 && age < MAX_AGE) return
    }
  } catch {
    // 旧缓存损坏或存储不可用时仍可联网加载。
  }
  try {
    const result = await commands.getCategories()
    if (result.status === 'error') {
      if (!cached) showError(result.error)
      return
    }
    if (!valid(result.data)) {
      if (!cached && Array.isArray(result.data?.categories) && !result.data?.blocks?.length)
        apply({ ...result.data, blocks: [] })
      return
    }
    apply(result.data)
    localStorage.setItem(key, JSON.stringify({ savedAt: Date.now(), data: result.data }))
  } catch (error) {
    console.error(error)
  }
}
