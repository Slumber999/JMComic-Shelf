// 滚动区的直接子元素按页码排列。二分查找避免每帧扫描整章。
export function pageAtOffset(pages: ArrayLike<Element>, offset: number) {
  let low = 0
  let high = pages.length
  while (low + 1 < high) {
    const mid = Math.floor((low + high) / 2)
    if ((pages[mid] as HTMLElement).offsetTop <= offset) low = mid
    else high = mid
  }
  return low
}
