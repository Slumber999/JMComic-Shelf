// 首块包含无法整除的余行，其他块等高。直接使用已加载的图片，避免重复请求。
export function drawPageBlocks(image: HTMLImageElement, canvas: HTMLCanvasElement, num: number): boolean {
  if (image.naturalWidth === 0 || image.naturalHeight === 0) return false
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
  return true
}
