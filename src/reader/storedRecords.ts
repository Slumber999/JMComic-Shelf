import { shallowReactive } from 'vue'

/// 每条记录独立存储。写入失败时保留内存状态，跨窗口更新只重读变化的键。
export function storedRecords<T>(prefix: string, normalize: (raw: unknown, id: number) => T | undefined) {
  const records = shallowReactive(new Map<number, T>())

  function reload(key: string) {
    if (!key.startsWith(prefix)) return
    const id = Number(key.slice(prefix.length))
    if (!Number.isFinite(id) || key !== prefix + id) return

    try {
      const text = localStorage.getItem(key)
      const value = text === null ? undefined : normalize(JSON.parse(text), id)
      if (value === undefined) records.delete(id)
      else records.set(id, value)
    } catch {
      // 单条损坏不影响其他记录
    }
  }

  try {
    const count = localStorage.length
    for (let i = 0; i < count; i++) {
      const key = localStorage.key(i)
      if (key !== null) reload(key)
    }
  } catch {
    // 部分 WebView 禁止访问本地存储
  }

  function sync(event: StorageEvent) {
    if (event.storageArea !== null && event.storageArea !== localStorage) return
    if (event.key === null) records.clear()
    else reload(event.key)
  }
  window.addEventListener('storage', sync)
  import.meta.hot?.dispose(() => window.removeEventListener('storage', sync))

  function set(id: number, value: T) {
    records.set(id, value)
    try {
      localStorage.setItem(prefix + id, JSON.stringify(value))
    } catch {
      // 存储空间不足时仍可在本窗口继续阅读
    }
  }

  function remove(id: number) {
    records.delete(id)
    try {
      localStorage.removeItem(prefix + id)
    } catch {
      // 本地存储不可用
    }
  }

  return { records, set, remove }
}
