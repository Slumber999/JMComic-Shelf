import { watch } from 'vue'

// Naive UI 在离场动画结束前会保留隐藏的菜单节点。
export function hasVisibleOverlay() {
  const selectors = '.n-modal-mask, .n-modal, .n-drawer, .n-base-select-menu, .n-dropdown-menu, .n-dialog'
  return Array.from(document.querySelectorAll<HTMLElement>(selectors)).some(
    element => element.getClientRects().length > 0 && getComputedStyle(element).visibility !== 'hidden',
  )
}

export function dismissOverlay() {
  document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))
}

export function useMenuEscape(visible: () => boolean, closeMenu: () => void) {
  // 菜单挂载在 body，焦点可能仍在抽屉或卡片外。只有菜单打开时才接管 Esc。
  watch(visible, (shown, _, cleanup) => {
    if (!shown) return
    function dismiss(event: KeyboardEvent) {
      if (event.key !== 'Escape') return
      event.preventDefault()
      event.stopPropagation()
      closeMenu()
    }
    document.addEventListener('keydown', dismiss, true)
    cleanup(() => document.removeEventListener('keydown', dismiss, true))
  })
}
