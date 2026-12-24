export type Operator = '+' | '-'

export function queryTags(query: string) {
  return [
    ...new Set(
      query
        .trim()
        .split(/\s+/)
        .filter((token) => /^[+-].+/.test(token)),
    ),
  ]
}

// 同一标签仅保留一个方向，重复点击取消。普通关键词保留原来的顺序。
export function toggleQueryTag(query: string, tag: string, operator: Operator) {
  const parts = query.trim().split(/\s+/).filter(Boolean)
  const token = operator + tag
  const rest = parts.filter((part) => part !== '+' + tag && part !== '-' + tag)
  if (!parts.includes(token)) rest.push(token)
  return rest.join(' ')
}
