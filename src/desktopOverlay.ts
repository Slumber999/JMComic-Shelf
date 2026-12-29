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
