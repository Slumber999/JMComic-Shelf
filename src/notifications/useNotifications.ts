import { computed, ref } from 'vue'
import type { NotificationItem } from '../bindings.ts'
import { commands } from '../bindings.ts'
import { showError } from '../errors.ts'
import { useStore } from '../store.ts'

/// 通知状态是模块级单例：配置页关掉后工具栏红点还得留着，组件卸载不能丢。
const notification = ref<NotificationItem>()
const markingRead = ref<boolean>(false)
/// 红点跟着官方 read 字段走：最新一条未读就亮
const hasUnreadNotification = computed(() => notification.value?.read === false)

/// 列表顺序不保证，按 id 取最大的一条：界面只展示最新这一条
function pickLatestNotification(list: NotificationItem[]): NotificationItem | undefined {
  let latest = list[0]
  for (const item of list) {
    if (item.id > latest.id) {
      latest = item
    }
  }
  return latest
}

let refreshSeq = 0
let owner: string | undefined

async function refreshNotifications() {
  const store = useStore()
  const uid = store.userProfile?.uid
  const seq = ++refreshSeq
  if (owner !== uid) notification.value = undefined
  owner = uid
  if (uid === undefined) return

  try {
    const result = await commands.getNotifications()
    if (seq !== refreshSeq || store.userProfile?.uid !== uid) return
    if (result.status === 'error') {
      console.error(result.error)
      return
    }
    const latest = pickLatestNotification(result.data.list ?? [])
    // 刷新请求可能先于标记已读发出，保留已经确认的已读状态。
    if (latest && latest.id === notification.value?.id && notification.value.read) latest.read = true
    notification.value = latest
  } catch (error) {
    console.error(error)
  }
}

async function markNotificationRead(): Promise<boolean> {
  const store = useStore()
  const current = notification.value
  const uid = store.userProfile?.uid
  if (uid === undefined || owner !== uid || current?.read !== false || markingRead.value) return false

  markingRead.value = true
  try {
    const result = await commands.markNotificationRead(current.id)
    if (owner !== uid || store.userProfile?.uid !== uid) return false
    if (result.status === 'error') {
      showError(result.error)
      return false
    }
    if (notification.value?.id === current.id) notification.value.read = true
    return true
  } catch (error) {
    console.error(error)
    return false
  } finally {
    markingRead.value = false
  }
}

export function useNotifications() {
  return { notification, markingRead, hasUnreadNotification, refreshNotifications, markNotificationRead }
}
