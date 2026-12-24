import { computed, nextTick, ref, watch, type Ref } from 'vue'

const key = 'novel:appearance:v1'
export const themes = ['black', 'paper'] as const
const defaults = { theme: 'black' as (typeof themes)[number], size: 18, spacing: 1.9 }
export type Appearance = typeof defaults

function load(): Appearance {
  try {
    const value = JSON.parse(localStorage.getItem(key) || '{}')
    return {
      theme: value.theme === 'paper' ? 'paper' : 'black',
      size: Number.isInteger(value.size) && value.size >= 14 && value.size <= 32 ? value.size : defaults.size,
      spacing:
        Number.isFinite(value.spacing) && value.spacing >= 1.4 && value.spacing <= 2.4
          ? value.spacing
          : defaults.spacing,
    }
  } catch {
    return { ...defaults }
  }
}

export function useNovelAppearance(container: Ref<HTMLElement | undefined>, showing: Ref<boolean>) {
  const appearance = ref(load())
  const layoutOpen = ref(false)
  watch(showing, () => {
    layoutOpen.value = false
  })
  const readingStyle = computed(() => ({
    '--novel-bg': appearance.value.theme === 'paper' ? '#f4ecd9' : '#000',
    '--novel-text': appearance.value.theme === 'paper' ? '#40362b' : '#d6d6d6',
    '--novel-size': appearance.value.size + 'px',
    '--novel-spacing': String(appearance.value.spacing),
  }))

  async function updateAppearance(change: Partial<Appearance>) {
    const host = container.value
    const rect = host?.getBoundingClientRect()
    // 用视口上部的段落作锚点，避免调大字号后跳到前面的段落。
    const y = rect ? rect.top + Math.min(128, rect.height * 0.25) : 0
    const anchor =
      rect && host?.scrollTop
        ? [0, 12, -12]
            .map((offset) =>
              document
                .elementsFromPoint(rect.left + rect.width / 2, y + offset)
                .find((el) => host.contains(el) && el.matches('.novel-paragraph')),
            )
            .find(Boolean)
        : undefined
    const before = anchor?.getBoundingClientRect()
    const ratio = host ? host.scrollTop / Math.max(1, host.scrollHeight - host.clientHeight) : 0
    appearance.value = { ...appearance.value, ...change }
    try {
      localStorage.setItem(key, JSON.stringify(appearance.value))
    } catch {
      // 存储不可用时仍保留本次阅读的设置。
    }
    if (!host || (!change.size && !change.spacing)) return
    await nextTick()
    if (container.value !== host) return
    if (anchor?.isConnected && before && before.height && ratio < 1) {
      const after = anchor.getBoundingClientRect()
      host.scrollTop += after.top + ((y - before.top) * after.height) / before.height - y
    } else {
      host.scrollTop = ratio * (host.scrollHeight - host.clientHeight)
    }
  }
  return { appearance, readingStyle, layoutOpen, updateAppearance }
}
