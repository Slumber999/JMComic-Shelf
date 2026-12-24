import type { UnlistenFn } from '@tauri-apps/api/event'

/// Tauri 的监听注册是异步的，组件先卸载时也要释放迟到的订阅。
export function eventListeners() {
  const unlisteners: UnlistenFn[] = []
  let stopped = false

  async function add(registration: Promise<UnlistenFn>, onReady?: () => Promise<void>): Promise<void> {
    try {
      const unlisten = await registration
      if (stopped) {
        unlisten()
        return
      }
      unlisteners.push(unlisten)
      await onReady?.()
    } catch (error) {
      console.error(error)
    }
  }

  function stop() {
    stopped = true
    for (const unlisten of unlisteners.splice(0)) unlisten()
  }

  return { add, stop }
}
