<script setup lang="tsx">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { markAuthReady, setErrorNotifier, showError } from './errors.ts'
import { listenLogErrors } from './logNotifications.ts'
import { commands } from './bindings.ts'
import type { Config } from './bindings.ts'
import { NAvatar, NDropdown, useMessage, useNotification } from 'naive-ui'
import LoginDialog from './dialogs/LoginDialog.vue'
import SearchPane from './panes/SearchPane.vue'
import ChapterPane from './panes/ChapterPane/ChapterPane.vue'
import ProgressesPane from './panes/ProgressesPane/ProgressesPane.vue'
import FavoritePane from './panes/FavoritePane.vue'
import AboutDialog from './dialogs/AboutDialog.vue'
import {
  PhClockCounterClockwise,
  PhGearSix,
  PhMagnifyingGlass,
  PhUser,
  PhX,
  PhBookmarkSimple,
  PhBooks,
  PhChatCircleDots,
  PhDownloadSimple,
  PhCaretDown,
} from '@phosphor-icons/vue'
import DownloadedPane from './panes/DownloadedPane/DownloadedPane.vue'
import { useStore } from './store.ts'
import { getCurrentWindow } from '@tauri-apps/api/window'
import RankingPane from './panes/RankingPane.vue'
import CommentsPane from './panes/CommentsPane.vue'
import WeeklySerialPane from './panes/WeeklySerialPane.vue'
import HistoryDrawer from './dialogs/HistoryDrawer.vue'
import NovelPane from './panes/NovelPane.vue'
import type { CurrentTabName } from './types.ts'
import { openComicDetail } from './openComicDetail.ts'
import SettingsDialog from './dialogs/SettingsDialog/SettingsDialog.vue'
import LoadingSpinner from './components/LoadingSpinner.vue'
import { useI18n } from './i18n.ts'
import { useNotifications } from './notifications/useNotifications.ts'
import { refreshFavoriteFolders } from './favoriteFolders.ts'

const store = useStore()
const { t, locale, setLocale } = useI18n()

const message = useMessage()
setErrorNotifier(useNotification())
listenLogErrors()

const loginDialogShowing = ref(false)
const active = ref<CurrentTabName>('search')
const panel = ref<'history' | 'settings' | 'tasks'>()
const panelOpen = computed(() => panel.value !== undefined)
function togglePanel(name: 'history' | 'settings' | 'tasks') {
  panel.value = panel.value === name ? undefined : name
}

const details = computed(() => store.currentTabName === 'chapter')
const discover = computed(() => [
  { key: 'search', label: t('tab.search') },
  { key: 'weekly', label: t('tab.ranking') },
  { key: 'serial', label: t('mobile.weeklyUpdate') },
  { key: 'novel', label: t('tab.novel') },
])
const discovery = computed(() => discover.value.find((item) => item.key === active.value))
const mainLinks = [
  { key: 'favorite', icon: PhBookmarkSimple, label: 'tab.favorite' },
  { key: 'downloaded', icon: PhBooks, label: 'desktop.local' },
  { key: 'comments', icon: PhChatCircleDots, label: 'common.comments' },
] as const
const panes = {
  search: SearchPane,
  weekly: RankingPane,
  serial: WeeklySerialPane,
  novel: NovelPane,
  favorite: FavoritePane,
  comments: CommentsPane,
  downloaded: DownloadedPane,
}

// 详情面板保留来源页的滚动位置，仍允许作者、标签和历史记录沿用原来的跳转。
watch(
  () => store.currentTabName,
  (tab) => {
    if (tab !== 'chapter') active.value = tab
    panel.value = undefined
  },
  { flush: 'sync' },
)
function navigate(tab: CurrentTabName) {
  panel.value = undefined
  store.currentTabName = tab
}
function dismiss(event: KeyboardEvent) {
  if (
    event.key !== 'Escape' ||
    event.defaultPrevented ||
    document.querySelector('.n-modal-mask, .n-modal, .n-drawer, .n-base-select-menu, .n-dropdown-menu, .n-dialog')
  )
    return
  closeTopPane()
}
function closeTopPane() {
  if (panel.value) panel.value = undefined
  else if (details.value) navigate(active.value)
}
onMounted(() => {
  window.addEventListener('keydown', dismiss)
})
onBeforeUnmount(() => {
  window.removeEventListener('keydown', dismiss)
})

const aboutDialogShowing = ref<boolean>(false)

const { hasUnreadNotification, refreshNotifications } = useNotifications()
/// 登录后刷新通知与收藏夹缓存
watch(
  () => store.userProfile,
  (profile) => {
    void refreshNotifications()
    if (profile !== undefined) {
      void refreshFavoriteFolders(true)
    }
  },
  { immediate: true },
)
/// 打开配置页时再刷新一次（不做常驻轮询）
watch(panel, (name) => {
  if (name === 'settings') void refreshNotifications()
})
let saveTimer: number | undefined
// 上一次成功保存的内容，用来跳过"其实没变"的保存（比如刚启动把配置读进来那一次）
let lastSavedConfig = ''

async function saveConfigNow() {
  saveTimer = undefined
  if (store.config === undefined) {
    return
  }

  const json = JSON.stringify(store.config)
  if (json === lastSavedConfig) {
    return
  }
  lastSavedConfig = json

  const result = await commands.saveConfig(store.config)
  if (result.status === 'error') {
    // 保存失败（比如代理地址不合法）时把记录清掉，下次改动还会再试一次
    lastSavedConfig = ''
    showError(result.error)
    return
  }
}

watch(
  () => store.config,
  () => {
    if (store.config === undefined) {
      return
    }
    if (saveTimer !== undefined) {
      window.clearTimeout(saveTimer)
    }
    saveTimer = window.setTimeout(() => void saveConfigNow(), 400)
  },
  { deep: true },
)

/// 记住用户调整后的窗口尺寸
function rememberWindowSize() {
  if (store.config === undefined) {
    return
  }
  store.config.windowWidth = window.innerWidth
  store.config.windowHeight = window.innerHeight
}

/// 今天是否已签到：undefined = 未登录或还没查到（这两种情况都不显示签到按钮）
const signedToday = ref<boolean>()
const signingIn = ref<boolean>(false)

/// 查今天是否已签到。未登录不查：后端会先走 get_user_profile 校验，未登录必然报「登录态无效或已过期」
async function refreshSignStatus() {
  if (store.userProfile === undefined) {
    signedToday.value = undefined
    return
  }

  const result = await commands.getSignStatus()
  if (result.status === 'error') {
    signedToday.value = false
    showError(result.error)
    return
  }
  signedToday.value = result.data.signed_today === true
}

// 登录（含启动时的自动登录、切换账号）后查一次，退出登录后状态复位、按钮随之消失
watch(
  () => store.userProfile,
  () => void refreshSignStatus(),
  { immediate: true },
)

/// 签到：成功后按钮立即消失；今天已经签过时后端也返回 Ok（already_signed），同样收起来
async function signInNow() {
  signingIn.value = true
  try {
    const result = await commands.signIn()
    if (result.status === 'error') {
      showError(result.error)
      return
    }

    signedToday.value = true
    if (result.data.already_signed === true) {
      message.success(t('sign.alreadySigned'))
      return
    }
    message.success(result.data.msg ?? t('sign.success'))
  } finally {
    signingIn.value = false
  }
}

/// 读配置：IPC 偶尔在窗口刚起来时失败，重试一次；仍失败只能停在加载页（没有配置发不出命令）
async function loadConfig(): Promise<Config | undefined> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    try {
      return await commands.getConfig()
    } catch (error) {
      console.error('读取配置失败', error)
      await new Promise((resolve) => window.setTimeout(resolve, 300))
    }
  }
  return undefined
}

/// 主窗口尺寸监听：退出时解绑，注册失败只记日志
let unlistenResize: (() => void) | undefined
onBeforeUnmount(() => unlistenResize?.())

onMounted(async () => {
  // 屏蔽浏览器右键菜单
  document.oncontextmenu = (event) => {
    event.preventDefault()
  }
  const config = await loadConfig()
  if (config === undefined) {
    return
  }
  store.config = config
  lastSavedConfig = JSON.stringify(config)
  // 界面语言跟着配置走
  setLocale(config.language)

  // 主窗口尺寸跟着配置走
  void getCurrentWindow()
    .onResized(rememberWindowSize)
    .then((unlisten) => {
      unlistenResize = unlisten
    })
    .catch((error: unknown) => console.error('监听窗口尺寸失败', error))
  if (store.config.autoLogin) {
    // 只有「登录后 / 没主动退出」才自动恢复；主动退出会把 autoLogin 关掉
    const restored = await commands.getUserProfile()
    if (restored.status === 'ok') {
      markAuthReady()
      store.userProfile = restored.data
      return
    }
    const expired = await commands.takeSessionExpired()
    if (expired.status === 'ok' && expired.data) {
      return
    }
    // 恢复不了（换过账号/退出过）再退回账号密码登录
    if (store.config.username !== '' && store.config.password !== '') {
      const result = await commands.login(store.config.username, store.config.password)
      if (result.status === 'error') {
        // 启动阶段自动登录失败多为网络还没热起来：只记日志，不弹给用户
        console.error(result.error)
        return
      }
      markAuthReady()
      store.userProfile = result.data
      message.success(t('app.autoLoginSuccess'))
    }
  }
})
</script>

<template>
  <div v-if="store.config === undefined" class="h-screen flex items-center justify-center text-orange">
    <loading-spinner :size="16" />
  </div>
  <div v-else class="desktop-shell">
    <nav class="rail">
      <div class="brand">
        <PhBooks :size="23" weight="duotone" />
        <span>{{ t('desktop.shelf') }}</span>
      </div>
      <n-dropdown
        trigger="hover"
        placement="bottom-start"
        :options="discover"
        :show-arrow="false"
        :delay="120"
        :duration="180"
        @select="navigate">
        <button
          class="link"
          :class="{ active: discovery }"
          aria-haspopup="menu"
          @click="navigate('search')"
          :aria-label="t('desktop.discover')">
          <PhMagnifyingGlass :size="18" />
          {{ discovery?.label ?? t('tab.search') }}
          <PhCaretDown :size="12" />
        </button>
      </n-dropdown>
      <button
        v-for="item in mainLinks"
        :key="item.key"
        class="link"
        :class="{ active: active === item.key }"
        @click="navigate(item.key)">
        <component :is="item.icon" :size="18" />
        {{ t(item.label) }}
      </button>
      <div class="spacer" />
      <button
        class="link"
        :class="{ active: panel === 'history' }"
        :title="t('tab.history')"
        @click="togglePanel('history')">
        <PhClockCounterClockwise :size="19" />
        <span>{{ t('tab.history') }}</span>
      </button>
      <button
        class="link"
        :class="{ active: panel === 'tasks' }"
        :title="t('desktop.tasks')"
        @click="togglePanel('tasks')">
        <PhDownloadSimple :size="19" />
        <span>{{ t('desktop.tasks') }}</span>
        <b v-if="store.taskCounts.unfinished" class="task-count" :class="{ failed: store.taskCounts.failed }">
          {{ store.taskCounts.unfinished > 99 ? '99+' : store.taskCounts.unfinished }}
        </b>
      </button>
      <button
        class="link"
        :class="{ active: panel === 'settings' }"
        :title="t('mobile.menuSettings')"
        @click="togglePanel('settings')">
        <PhGearSix :size="19" />
        <span>{{ t('mobile.menuSettings') }}</span>
        <i v-if="hasUnreadNotification" />
      </button>
      <n-dropdown
        trigger="click"
        :options="[
          ...(signedToday === false ? [{ key: 'sign', label: t('sign.button'), disabled: signingIn }] : []),
          { key: 'login', label: store.userProfile ? t('account.switchAccount') : t('app.login') },
          { key: 'about', label: t('app.about') },
        ]"
        @select="(key:string)=> key==='sign' ? signInNow() : key==='login' ? loginDialogShowing=true : aboutDialogShowing=true">
        <button class="link account" :title="store.userProfile?.username ?? t('app.login')">
          <n-avatar v-if="store.userProfile" round :size="23" :src="store.userProfile.photo" />
          <PhUser v-else :size="19" />
          <span>{{ store.userProfile?.username ?? t('app.login') }}</span>
          <i v-if="signedToday === false" />
        </button>
      </n-dropdown>
    </nav>
    <main class="workspace">
      <div :key="locale" class="pages" :inert="details || panelOpen">
        <section v-for="(pane, key) in panes" :hidden="active !== key" :key="key" class="page">
          <component :is="pane" />
        </section>
      </div>
      <transition name="fade">
        <button v-if="details || panelOpen" class="shade" :aria-label="t('desktop.close')" @click="closeTopPane" />
      </transition>
      <transition name="slide">
        <aside v-if="details" class="side-pane detail-pane" :inert="panelOpen">
          <div class="pane-title">
            {{ t('tab.chapter') }}
            <button class="link" :title="t('desktop.close')" @click="navigate(active)"><PhX :size="17" /></button>
          </div>
          <div v-if="store.detailRequest" class="pending-detail" :aria-busy="!store.detailRequest.failed" role="status">
            <template v-if="store.detailRequest.failed">
              <span>{{ t('desktop.detailFailed') }}</span>
              <button class="link active" @click="openComicDetail(store.detailRequest.id)">
                {{ t('common.retry') }}
              </button>
            </template>
            <template v-else>
              <LoadingSpinner :size="16" />
              <span>{{ t('common.loading') }}</span>
            </template>
            <small>JM{{ store.detailRequest.id }}</small>
          </div>
          <div v-else class="pane-body"><ChapterPane /></div>
        </aside>
      </transition>
      <transition name="slide">
        <aside v-if="panel === 'history'" class="side-pane history-pane" :aria-label="t('tab.history')">
          <HistoryDrawer @close="panel = undefined" />
        </aside>
      </transition>
      <transition name="slide">
        <aside v-if="panel === 'settings'" class="side-pane preferences">
          <div class="pane-title">
            {{ t('mobile.menuSettings') }}
            <button class="link" :title="t('desktop.close')" @click="panel = undefined">
              <PhX :size="17" />
            </button>
          </div>
          <SettingsDialog />
        </aside>
      </transition>
      <!-- 下载、导出事件由任务面板监听，关闭抽屉时保留组件。 -->
      <transition name="slide">
        <aside v-show="panel === 'tasks'" class="side-pane tasks">
          <ProgressesPane @close="panel = undefined" />
        </aside>
      </transition>
    </main>
    <LoginDialog v-model:showing="loginDialogShowing" />
    <AboutDialog v-model:showing="aboutDialogShowing" />
  </div>
</template>

<style scoped>
.desktop-shell {
  display: flex;
  flex-direction: column;
  height: 100vh;
  overflow: hidden;
  background: white;
  color: #292a2d;
}
.rail,
.link,
.brand,
.pane-title {
  display: flex;
  align-items: center;
}
.rail {
  flex: none;
  padding: 9px 12px;
  gap: 3px;
  border-bottom: 1px solid #eeedeb;
  z-index: 20;
  background: white;
}
.brand {
  margin: 0 8px 0 3px;
  color: #ef751c;
  font-size: 18px;
  font-weight: 700;
  gap: 9px;
}
.spacer {
  flex: 1;
}
.link {
  position: relative;
  cursor: pointer;
  background: transparent;
  border: none;
  color: inherit;
  border-radius: 8px;
  gap: 6px;
  padding: 0 10px;
  height: 36px;
  font: inherit;
  white-space: nowrap;
}
.link:hover {
  background: #f5f5f4;
}
.link.active {
  background: #fff1e6;
  color: #c35609;
  font-weight: 600;
}
.task-count {
  margin-left: auto;
  padding: 1px 6px;
  border-radius: 12px;
  font: 600 11px/16px system-ui;
  color: #a74a04;
  background: #ffead6;
}
.task-count.failed {
  color: #ac3530;
  background: #ffe5e2;
}
@media (width < 712px) {
  .task-count {
    position: absolute;
    right: -5px;
    top: -1px;
    line-height: 14px;
    padding: 0 4px;
  }
}
.link i {
  position: absolute;
  top: 6px;
  right: 6px;
  width: 6px;
  height: 6px;
  background: #ef7418;
  border-radius: 50%;
}
.rail .brand span,
.rail .link > span:not(.n-avatar) {
  display: none;
}
.workspace {
  overflow: hidden;
  position: relative;
  flex: 1;
  display: flex;
  min-width: 0;
  min-height: 0;
}
.pages,
.pane-body {
  flex: 1;
  min-width: 0;
  min-height: 0;
}
.pages {
  padding: 6px 8px 0;
}
.page {
  height: 100%;
  overflow: auto;
}
.page :deep(.comic-grid) {
  display: grid;
  gap: 10px;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, 128px), 1fr));
  align-content: start;
}
.side-pane {
  display: flex;
  flex-direction: column;
  position: absolute;
  inset: 0 0 0 auto;
  width: min(540px, 96%);
  box-sizing: border-box;
  background: white;
  z-index: 5;
  border-left: 1px solid #eee;
  box-shadow: -6px 0 22px #2328300b;
}
.pending-detail {
  flex: 1;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 10px;
  color: #757575;
}
.pending-detail small {
  color: #999;
}
.detail-pane[inert] {
  pointer-events: none;
  visibility: hidden;
}
.slide-enter-active,
.slide-leave-active {
  transition: transform 0.2s ease;
}
.slide-enter-from,
.slide-leave-to {
  transform: translateX(100%);
}
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.18s;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
@media (prefers-reduced-motion: reduce) {
  .slide-enter-active,
  .slide-leave-active,
  .fade-enter-active,
  .fade-leave-active {
    transition: none;
  }
}
.pane-body {
  overflow: auto;
}
.pane-title {
  justify-content: space-between;
  padding: 7px 10px 5px 16px;
  font-weight: 600;
  border-bottom: 1px solid #eee;
}
.shade {
  position: absolute;
  inset: 0;
  border: 0;
  background: #20293c25;
  z-index: 4;
}
.tasks {
  padding: 14px 8px 0;
  width: min(560px, 96%);
}
/* 五列最低宽度为 5 × 128 + 4 × 10，加两层左右内边距 32，隐藏滚动条后无需预留槽位。 */
@media (min-width: 712px) {
  .desktop-shell {
    flex-direction: row;
  }
  .rail {
    flex-direction: column;
    /* 窄窗口先给四列卡片留足空间，随窗口逐渐展开侧栏。 */
    box-sizing: border-box;
    width: clamp(132px, 45vw - 195px, 173px);
    align-items: stretch;
    background: #fafaf9;
    border: 0;
    border-right: 1px solid #eeedeb;
    padding: 20px clamp(6px, 5vw - 30px, 10px);
    gap: 6px;
  }
  .brand {
    margin: 0 10px 20px;
  }
  .brand span {
    color: #292a2d;
  }
  .rail .brand span,
  .rail .link > span:not(.n-avatar) {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .rail .link {
    width: 100%;
    height: 40px;
    gap: 10px;
    padding: 0 12px;
  }
  .rail .link :deep(svg) {
    flex: none;
  }
  .rail .account {
    border-top: 1px solid #efeeed;
    padding-top: 6px;
  }
  .pages {
    padding: 12px clamp(8px, 7vw - 43px, 14px) 0;
  }
}
:global(.n-notification-main__header) {
  @apply break-words;
}

:global(.n-tabs-pane-wrapper) {
  @apply h-full;
}

:deep(.n-tabs-nav) {
  @apply px-2;
}
</style>
