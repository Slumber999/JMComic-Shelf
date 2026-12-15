import { ref } from 'vue'

/// 搜索会话：只要搜索屏处于搜索/筛选态就为 true，直到用户主动重置。
/// 不跟随组件挂载/卸载：屏幕在分页器里可能被卸载，会话本身还在。
export const searchSessionActive = ref(false)

interface ResetHandler {
  token: number
  handler: () => void
}

// 多层页面里可能同时挂多个搜索屏：按注册顺序保存，返回时只重置最上层的那个
let resetHandlers: ResetHandler[] = []
let resetToken = 0

/// 搜索屏挂载时注册「回到初始态」的实现；返回本次注册的序号
export function setSearchResetHandler(handler?: () => void): number {
  resetToken += 1
  if (handler !== undefined) {
    resetHandlers.push({ token: resetToken, handler })
  }
  return resetToken
}

/// 只注销自己注册的那一个
export function clearSearchResetHandler(token: number) {
  resetHandlers = resetHandlers.filter((entry) => entry.token !== token)
}

export function beginSearchSession() {
  searchSessionActive.value = true
}

export function endSearchSession() {
  searchSessionActive.value = false
}

/// 返回键：先结束会话，再让搜索屏回到空闲态
export function resetSearchMode() {
  endSearchSession()
  const handler = resetHandlers[resetHandlers.length - 1]
  handler?.handler()
}

export function searchIsActive(): boolean {
  return searchSessionActive.value
}
