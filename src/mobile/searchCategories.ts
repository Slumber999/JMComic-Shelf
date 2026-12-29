import { computed } from 'vue'
import type { CategoryNode } from '../bindings.ts'
import { useStore } from '../store.ts'
import { t } from '../i18n.ts'

export const TAG_BEFORE_ENGLISH = ['禁漫去碼', '禁漫漢化組']
export const ENGLISH_MANGA_TAG = 'English Manga'

export interface SearchCategory {
  id: string
  label: string
  category?: CategoryNode
}

// 排行榜的子分类也使用此顺序，但不受首页按钮隐藏设置影响。
export function useTopCategories() {
  const store = useStore()
  return computed(() => {
    const list = (store.categoryResp?.categories ?? []).filter((category) => category.name && category.slug)
    const before = list.filter((category) => TAG_BEFORE_ENGLISH.includes(category.name))
    const rest = list.filter((category) => !TAG_BEFORE_ENGLISH.includes(category.name))
    const english = rest.findIndex((category) => category.name === ENGLISH_MANGA_TAG)
    if (english < 0 || !before.length) return list
    return [...rest.slice(0, english), ...before, ...rest.slice(english)]
  })
}

// 设置页和搜索页共享固定入口与服务端分类。分类名可随语言变化，保存顺序只用 id。
export function useSearchCategories(categories = useTopCategories()) {
  return computed(() => {
    const items: SearchCategory[] = [
      { id: 'latest', label: t('ranking.all') },
      { id: 'novel', label: t('tab.novel') },
      { id: 'ranking', label: t('tab.ranking') },
      { id: 'weekly', label: t('mobile.weeklyUpdate') },
    ]
    // 去码走标签搜索。即使分类尚未加载或没有英文分类，也保留这个独立入口。
    const unrated = { id: 'unrated', label: t('mobile.unrated') }
    for (const category of categories.value) {
      if (['禁漫去碼', '禁漫去码'].includes(category.name)) continue
      items.push({ id: 'category:' + category.id, label: category.name, category })
    }
    const english = items.findIndex((item) => item.category?.name === ENGLISH_MANGA_TAG)
    items.splice(english < 0 ? items.length : english, 0, unrated)
    return items
  })
}
