const drawings = new WeakMap<HTMLCanvasElement, { image: HTMLImageElement; src: string; blocks: number }>()

export function isPageDrawn(image: HTMLImageElement, canvas: HTMLCanvasElement, num: number): boolean {
  const previous = drawings.get(canvas)
  return (
    previous?.image === image &&
    previous.src === image.src &&
    previous.blocks === num &&
    canvas.width === image.naturalWidth &&
    canvas.height === image.naturalHeight
  )
}

// 首块包含无法整除的余行，其他块等高。直接使用已加载的图片，避免重复请求。
export function drawPageBlocks(image: HTMLImageElement, canvas: HTMLCanvasElement, num: number): boolean {
  if (image.naturalWidth === 0 || image.naturalHeight === 0) return false
  // 视口前后两页反复进入绘制队列时，复用已完成的同一幅图。
  if (isPageDrawn(image, canvas, num)) return true
  drawings.delete(canvas)
  const width = image.naturalWidth
  const height = image.naturalHeight
  canvas.width = width
  canvas.height = height
  const context = canvas.getContext('2d')
  if (context === null) return false
  const remainder = height % num
  const baseHeight = Math.floor(height / num)
  for (let i = 0; i < num; i += 1) {
    let copyHeight = baseHeight
    let py = baseHeight * i
    const y = height - baseHeight * (i + 1) - remainder
    if (i === 0) {
      copyHeight += remainder
    } else {
      py += remainder
    }
    context.drawImage(image, 0, y, width, copyHeight, 0, py, width, copyHeight)
  }
  drawings.set(canvas, { image, src: image.src, blocks: num })
  return true
}
