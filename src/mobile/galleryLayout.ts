import type { GalleryItem } from '../bindings.ts'

export function aspect(item: Pick<GalleryItem, 'width' | 'height'>) {
  return item.width > 0 && item.height > 0 ? item.width / item.height : 1 / 1.4
}

// 与 .tile 的宽度、长图高度上限和列间距一致。
export function galleryColumns(items: GalleryItem[], width: number, viewportHeight: number) {
  const columns: GalleryItem[][] = [[], []]
  const heights = [0, 0]
  const tileWidth = (width - 6) / 2
  for (const item of items) {
    const column = heights[0] <= heights[1] ? 0 : 1
    columns[column].push(item)
    heights[column] += Math.min(tileWidth / aspect(item), viewportHeight * 0.62) + 6
  }
  return columns
}

type Rect = { left: number; top: number; width: number; height: number }

// 对两端取整后相减，防止贴着右边或下边时多出一个像素。
export function cropPixels(
  rect: Rect,
  frame: Pick<Rect, 'width' | 'height'>,
  item: Pick<GalleryItem, 'width' | 'height'>,
) {
  if (!frame.width || !frame.height || !rect.width || !rect.height || item.width < 16 || item.height < 16) return
  function axis(start: number, size: number, display: number, pixels: number) {
    const scale = pixels / display
    const from = Math.min(pixels - 16, Math.max(0, Math.round(start * scale)))
    const to = Math.min(pixels, Math.max(from + 16, Math.round((start + size) * scale)))
    return [from, to - from]
  }
  const [x, width] = axis(rect.left, rect.width, frame.width, item.width)
  const [y, height] = axis(rect.top, rect.height, frame.height, item.height)
  return { x, y, width, height }
}
