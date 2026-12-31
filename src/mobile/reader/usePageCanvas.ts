import { nextTick, watch, type Ref } from 'vue'
import { drawPageBlocks, isPageDrawn } from '../../reader/pageBlocks.ts'
import type { ReadingMode } from './useReaderGestures.ts'

interface CanvasOptions {
  readingMode: Readonly<Ref<ReadingMode>>
  scrollContainer: Ref<HTMLElement | undefined>
  pagedImage: Ref<HTMLImageElement | undefined>
  blockNums: Readonly<Ref<number[]>>
  pageIndex: Readonly<Ref<number>>
  pageCount: Readonly<Ref<number>>
}

/// 仅保留附近的 canvas
const CANVAS_KEEP = 10
const PAGE_LOAD_RADIUS = 2

export function readAsBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result ?? '')
      resolve(result.slice(result.indexOf(',') + 1))
    }
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(blob)
  })
}

export function usePageCanvas(options: CanvasOptions) {
  const { readingMode, scrollContainer, pagedImage, blockNums, pageIndex, pageCount } = options
  // ---------- 切图还原（官方 H5 canvas 方案） ----------
  function blockNumAt(index: number): number {
    return blockNums.value[index] ?? 0
  }

  function findPageCanvas(index: number): HTMLCanvasElement | undefined {
    if (readingMode.value === 'paged') {
      return scrollContainer.value?.querySelector<HTMLCanvasElement>('.paged-canvas') ?? undefined
    }
    const page = scrollContainer.value?.querySelector<HTMLElement>(`[data-page-index="${index}"]`)
    return page?.querySelector<HTMLCanvasElement>('.scroll-canvas') ?? undefined
  }

  function canvasNeeded(index: number): boolean {
    return Math.abs(index - pageIndex.value) <= CANVAS_KEEP
  }

  /// 与官方 utils/Function.ts 的 scramble_image 相同：按块数把原图重新画到 canvas。
  /// 从原图直接绘制 canvas
  function drawScrambledPage(index: number, image: HTMLImageElement): boolean {
    const num = blockNumAt(index)
    if (num <= 1) return true
    const canvas = findPageCanvas(index)
    // 窗口外暂不绘制
    if (canvas === undefined) return true
    try {
      return drawPageBlocks(image, canvas, num)
    } catch (error) {
      console.error(error)
      return false
    }
  }

  function findScrollImage(index: number): HTMLImageElement | undefined {
    const page = scrollContainer.value?.querySelector<HTMLElement>(`[data-page-index="${index}"]`)
    return page?.querySelector<HTMLImageElement>('img.scroll-image') ?? undefined
  }

  /// 处理当前页前后两页
  function drawNearbyScrambledPages() {
    if (readingMode.value === 'paged') {
      const image = pagedImage.value
      if (image !== undefined && image !== null && image.naturalWidth > 0) {
        drawScrambledPage(pageIndex.value, image)
      }
      return
    }
    const start = Math.max(0, pageIndex.value - PAGE_LOAD_RADIUS)
    const end = Math.min(pageCount.value - 1, pageIndex.value + PAGE_LOAD_RADIUS)
    for (let index = start; index <= end; index += 1) {
      const image = findScrollImage(index)
      if (image !== undefined && image.naturalWidth > 0) {
        drawScrambledPage(index, image)
      }
    }
  }

  watch([blockNums, pageIndex], () => {
    void nextTick(drawNearbyScrambledPages)
  })

  async function canvasPngBase64(index: number): Promise<string | undefined> {
    const canvas = findPageCanvas(index)
    const image = readingMode.value === 'paged' ? pagedImage.value : findScrollImage(index)
    if (!canvas || !image || !isPageDrawn(image, canvas, blockNumAt(index))) return undefined
    if (readingMode.value === 'paged' && index !== pageIndex.value) return undefined
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'))
    if (blob === null) return undefined
    return await readAsBase64(blob)
  }

  return { blockNumAt, drawScrambledPage, canvasNeeded, canvasPngBase64 }
}
