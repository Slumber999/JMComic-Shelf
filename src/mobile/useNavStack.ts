import { computed, inject, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import type { InjectionKey, Ref } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import type { Comic, NovelMeta } from '../bindings.ts'
import { resetSearchMode, searchIsActive } from './searchMode.ts'
import { exitSelection, selectionActive } from './selectionMode.ts'

/// 菜单只列根屏，历史、任务和详情等由根屏压入。
/// 详情用一个屏：目标是漫画还是小说由 ScreenTarget 决定，外壳据此选渲染哪个详情
export type MobileScreen =
  | 'search'
  | 'favorite'
  | 'ranking'
  | 'novel'
  | 'local'
  | 'history'
  | 'comments'
  | 'settings'
  | 'tasks'
  | 'detail'

export interface DetailTarget {
  comicId: number
  title: string
  /// 本地库存等已经握有完整详情时直接带上，详情页无需先请求服务器
  comic?: Comic
}

export interface NovelTarget {
  novel: NovelMeta
}

export interface SearchTarget {
  keyword: string
}

export type ScreenTarget = DetailTarget | NovelTarget | SearchTarget

export function isNovelTarget(target: ScreenTarget | undefined): target is NovelTarget {
  return target !== undefined && 'novel' in target
}

export function isSearchTarget(target: ScreenTarget | undefined): target is SearchTarget {
  return target !== undefined && 'keyword' in target
}

export interface NavEntry {
  screen: MobileScreen
  target?: ScreenTarget
}

const EXIT_HINT_MS = 2000

// 每层只注销自己。下层先卸载、关闭后再打开另一层时，不会误关栈顶。
const overlays: Array<() => void> = []
const inlinePanels: Array<() => void> = []
export const screenActiveKey: InjectionKey<Ref<boolean>> = Symbol('screen-active')
function registerLayer(stack: Array<() => void>, showing: Ref<boolean>, close: () => void) {
  watch(
    showing,
    (visible, _, cleanup) => {
      if (!visible) return
      const layer = () => close()
      stack.push(layer)
      cleanup(() => {
        const index = stack.indexOf(layer)
        if (index >= 0) stack.splice(index, 1)
      })
    },
    { flush: 'sync', immediate: true },
  )
}

export function useOverlayLayer(
  showing: Ref<boolean>,
  close = () => {
    showing.value = false
  },
) {
  registerLayer(overlays, showing, close)
}

// 分组和筛选等随页面停留在后台。仅当前层级的页面能消费返回键。
export function usePageLayer(
  showing: Ref<boolean>,
  close = () => {
    showing.value = false
  },
) {
  const active = inject(screenActiveKey, ref(true))
  registerLayer(
    inlinePanels,
    computed(() => active.value && showing.value),
    close,
  )
}

export function useNavStack(root: MobileScreen = 'search') {
  const stack = ref<NavEntry[]>([{ screen: root }])
  const exitHintVisible = ref(false)

  const current = computed(() => stack.value[stack.value.length - 1].screen)
  const currentTarget = computed(() => stack.value[stack.value.length - 1].target)
  const currentDetail = computed(() => {
    const target = currentTarget.value
    return target !== undefined && !isNovelTarget(target) && !isSearchTarget(target) ? target : undefined
  })
  const canPop = computed(() => stack.value.length > 1)

  let exitTimer: ReturnType<typeof setTimeout> | undefined

  function clearExitHint() {
    exitHintVisible.value = false
    if (exitTimer !== undefined) {
      clearTimeout(exitTimer)
      exitTimer = undefined
    }
  }

  function push(screen: MobileScreen, target?: ScreenTarget) {
    clearExitHint()
    // 同一本漫画已在栈里：直接退到原来那层，不重复压栈
    if (screen === 'detail' && target !== undefined && !isNovelTarget(target) && !isSearchTarget(target)) {
      const index = stack.value.findIndex(
        (entry) =>
          entry.screen === 'detail' &&
          entry.target !== undefined &&
          !isNovelTarget(entry.target) &&
          !isSearchTarget(entry.target) &&
          entry.target.comicId === target.comicId,
      )
      if (index >= 0) {
        stack.value = stack.value.slice(0, index + 1)
        return
      }
    }
    stack.value = [...stack.value, { screen, target }]
  }

  function replace(screen: MobileScreen) {
    clearExitHint()
    stack.value = [{ screen }]
  }

  function pop() {
    clearExitHint()
    if (stack.value.length > 1) stack.value = stack.value.slice(0, -1)
  }

  async function exitApp() {
    clearExitHint()
    if (!isTauri()) return
    try {
      await invoke('exit_app')
    } catch (error) {
      console.error('退出应用失败', error)
    }
  }

  /// 唯一的返回入口：Android 原生通过 window.__jmBack() 调进来
  function handleBack() {
    if (overlays.length) {
      clearExitHint()
      overlays[overlays.length - 1]()
      return
    }
    if (selectionActive(current.value)) {
      clearExitHint()
      exitSelection(current.value)
      return
    }
    if (inlinePanels.length) {
      clearExitHint()
      inlinePanels[inlinePanels.length - 1]()
      return
    }
    if (stack.value.length > 1) {
      pop()
      return
    }
    if (current.value !== root) {
      clearExitHint()
      replace(root)
      return
    }
    if (searchIsActive()) {
      clearExitHint()
      resetSearchMode()
      return
    }
    if (exitHintVisible.value) {
      void exitApp()
      return
    }
    clearExitHint()
    exitHintVisible.value = true
    exitTimer = setTimeout(() => {
      exitHintVisible.value = false
      exitTimer = undefined
    }, EXIT_HINT_MS)
  }

  onMounted(() => {
    ;(window as Window & { __jmBack?: () => boolean }).__jmBack = () => {
      handleBack()
      return true
    }
  })

  onBeforeUnmount(() => {
    delete (window as Window & { __jmBack?: () => boolean }).__jmBack
    clearExitHint()
  })

  return {
    stack,
    current,
    currentTarget,
    currentDetail,
    canPop,
    exitHintVisible,
    push,
    replace,
    pop,
  }
}
