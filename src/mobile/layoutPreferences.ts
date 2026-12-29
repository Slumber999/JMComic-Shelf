import { shallowRef } from 'vue'

export const defaults = {
  pages: ['search', 'favorite', 'local', 'comments', 'settings'],
  categories: [] as string[],
  home: ['officialTags', 'savedTags', 'localTags', 'history', 'recent'],
  readerRail: ['prev', 'catalog', 'comments', 'next'],
  readerTools: ['back', 'favorite', 'hand'],
}
export type LayoutGroup = keyof typeof defaults
export type Arrangement = { order: string[]; hidden: string[] }
export type Layout = Partial<Record<LayoutGroup, Arrangement>>
const key = 'view:layout:v1'

export function canHideItems(group: LayoutGroup) {
  return group !== 'pages'
}

function ids(value: unknown): string[] {
  return Array.isArray(value)
    ? [...new Set(value.filter((id): id is string => typeof id === 'string' && id.length > 0))]
    : []
}

function readLayout(): Layout {
  try {
    const source = JSON.parse(localStorage.getItem(key) ?? '{}')
    const layout: Layout = {}
    for (const group of Object.keys(defaults) as LayoutGroup[]) {
      const entry = source?.[group]
      if (entry) layout[group] = { order: ids(entry.order), hidden: ids(entry.hidden) }
    }
    return layout
  } catch {
    return {}
  }
}

const preferences = shallowRef<Layout>(readLayout())

export function layoutDraft(): Layout {
  return JSON.parse(JSON.stringify(preferences.value))
}

export function saveLayout(layout: Layout) {
  const json = JSON.stringify(layout)
  localStorage.setItem(key, json)
  preferences.value = JSON.parse(json)
}

export const divider = 'readerDivider'
export const isReaderSpacer = (id: string) => /^spacer:[1-9]\d*$/.test(id)

export function addReaderSpacer(layout: Layout) {
  const ids = new Set(readerRows(layout).order)
  let index = 1
  while (ids.has('spacer:' + index)) index++
  const id = 'spacer:' + index
  const { order, hidden } = arrange('readerRail', layout)
  layout.readerRail = { order: [...order, id], hidden }
  return id
}

export function removeReaderSpacer(layout: Layout, id: string) {
  if (!isReaderSpacer(id)) return
  for (const key of ['readerRail', 'readerTools'] as const) {
    const section = layout[key]
    if (section?.order.includes(id)) {
      layout[key] = {
        order: section.order.filter((item) => item !== id),
        hidden: section.hidden.filter((item) => item !== id),
      }
    }
  }
}

export function readerRows(layout: Layout) {
  const rail = arrange('readerRail', layout)
  const tools = arrange('readerTools', layout)
  return {
    order: [...rail.order, divider, ...tools.order],
    visible: [...rail.visible, divider, ...tools.visible],
    hidden: [...rail.hidden, ...tools.hidden],
  }
}

// 两栏共用一个顺序，移动分界线两侧的按钮时，隐藏项仍留在原栏。
export function moveReaderItem(layout: Layout, id: string, target: number) {
  const { order, visible, hidden } = readerRows(layout)
  if (id === divider || !visible.includes(id) || target < 0 || target >= visible.length) return
  order.splice(order.indexOf(id), 1)
  visible.splice(visible.indexOf(id), 1)
  order.splice(target === visible.length ? order.length : order.indexOf(visible[target]), 0, id)
  const split = order.indexOf(divider)
  const section = (ids: string[]) => ({ order: ids, hidden: hidden.filter((key) => ids.includes(key)) })
  layout.readerRail = section(order.slice(0, split))
  layout.readerTools = section(order.slice(split + 1))
}

// 分类由接口动态提供。忽略下线项，新分类按服务端顺序追加。
export function arrange(group: LayoutGroup, layout: Layout, available: string[] = defaults[group]) {
  const entry = layout[group]
  if (group === 'readerRail' || group === 'readerTools') {
    const other = group === 'readerRail' ? 'readerTools' : 'readerRail'
    const taken = new Set(layout[other]?.order)
    // 兼容旧版单栏偏好。损坏的重复项优先留在默认栏。
    const spacers = entry?.order.filter((id) => isReaderSpacer(id) && (group === 'readerRail' || !taken.has(id))) ?? []
    available = [...defaults[group], ...defaults[other]].filter((id) =>
      defaults[group].includes(id)
        ? !taken.has(id) || entry?.order.includes(id)
        : entry?.order.includes(id) && !taken.has(id),
    )
    available.push(...spacers)
  }
  const known = new Set(available)
  const defaultHidden = group === 'home' ? ['history', 'recent'] : []
  const hidden = new Set(canHideItems(group) ? (entry?.hidden ?? defaultHidden) : [])
  const order = [...new Set([...(entry?.order ?? []), ...available])].filter((id) => known.has(id))
  return { order, visible: order.filter((id) => !hidden.has(id)), hidden: order.filter((id) => hidden.has(id)) }
}

export function visibleItems(group: LayoutGroup, available?: string[]) {
  return arrange(group, preferences.value, available).visible
}
