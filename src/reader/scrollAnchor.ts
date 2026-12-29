import { pageAtOffset } from './pageAtOffset.ts'

// 按实际视口定位，快速滑动时响应式页码可能还停在上一帧。
export function captureAnchor(container?: HTMLElement, layer = container, scale = 1, translate = 0) {
  if (!container || !layer || !layer.children.length) return
  const marker = container.clientHeight * 0.4
  const y = (container.scrollTop + marker - translate) / scale
  const page = layer.children[pageAtOffset(layer.children, y)] as HTMLElement
  if (page.dataset.pageIndex === undefined || !page.offsetHeight) return
  const fraction = (y - page.offsetTop) / page.offsetHeight
  return () => {
    if (!page.isConnected || page.parentElement !== layer) return
    const offset = page.offsetTop + fraction * page.offsetHeight
    container.scrollTop = offset * scale + translate - marker
  }
}
