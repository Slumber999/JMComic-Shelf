<script setup lang="ts">
import SelectionMenu, { type TextQuery } from '../components/SelectionMenu.vue'
import { computed, onMounted, ref, watch } from 'vue'
import type { Component } from 'vue'
import { NAvatar, useDialogReactiveList, useMessage, useNotification } from 'naive-ui'
import { PhClockCounterClockwise, PhDownloadSimple, PhGift, PhLightning } from '@phosphor-icons/vue'
import { isTauri } from '@tauri-apps/api/core'
import LoginDialog from '../dialogs/LoginDialog.vue'
import MobileNovelReader from './MobileNovelReader.vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { commands } from '../bindings.ts'
import type { Config, SignStatus } from '../bindings.ts'
import { markAuthReady, showError, setErrorNotifier } from '../errors.ts'
import { listenLogErrors } from '../logNotifications.ts'
import { setLocale, useI18n } from '../i18n.ts'
import { useStore } from '../store.ts'
import { useNotifications } from '../notifications/useNotifications.ts'
import FanMenu from './components/FanMenu.vue'
import { fanMenuEnabled } from './useFanMenu.ts'
import { useSwipeDismiss } from './useSwipeDismiss.ts'
import LinePanel from './components/LinePanel.vue'
import ScreenPage from './components/ScreenPage.vue'
import MobileComicReader from './MobileComicReader.vue'
import DetailScreen from './screens/DetailScreen.vue'
import SearchScreen from './screens/SearchScreen.vue'
import NovelDetailScreen from './screens/NovelDetailScreen.vue'
import TasksScreen from './screens/TasksScreen.vue'
import HistoryScreen from './screens/HistoryScreen.vue'
import NovelScreen from './screens/NovelScreen.vue'
import RankingScreen from './screens/RankingScreen.vue'
import { isNovelTarget, isSearchTarget, useNavStack, useOverlayLayer } from './useNavStack.ts'
import type { NavEntry, ScreenTarget, MobileScreen } from './useNavStack.ts'
import { retryResult } from './netRetry.ts'
import { useTaskProgress } from './useTaskProgress.ts'
import { refreshFavoriteFolders } from '../favoriteFolders.ts'
import { SHELL_SCREEN_COMPONENTS, isShellScreen } from './shellScreens.ts'
import { visibleItems } from './layoutPreferences.ts'
import { usePagerSwipe } from './usePagerSwipe.ts'

useSwipeDismiss()

const store = useStore()
const { t } = useI18n()
const message = useMessage()
setErrorNotifier(useNotification())
if (isTauri()) {
  listenLogErrors()
}

const { current, currentTarget, exitHintVisible, stack, push, replace, pop } = useNavStack('search')
const dialogs = useDialogReactiveList()
useOverlayLayer(computed(() => dialogs.value.length > 0), () => dialogs.value[dialogs.value.length - 1]?.destroy())

/// 详情屏按目标类型二选一：小说目标渲染小说详情，其余渲染漫画详情
const novelTarget = computed(() => {
  const target = currentTarget.value
  return isNovelTarget(target) ? target.novel : undefined
})

/// 压入的搜索页和根屏同名，始终按栈底确定分页位置。排序不改变当前页面。
const pagerEl = ref<HTMLElement>()
const screens = computed(() => visibleItems('pages').filter(isShellScreen))
const rootScreen = computed(() => stack.value[0].screen)
const activeIndex = computed(() => screens.value.findIndex((screen) => screen === rootScreen.value))
/// 已经打开过的屏（访问过就保留，返回时数据/位置都还在）
const visitedScreens = ref(new Set<MobileScreen>(['search']))
/// 扇形菜单展开时禁用滑动切页（遮罩在挡点击）
const fanOpen = ref(false)
watch(fanMenuEnabled, (enabled) => {
  if (!enabled) {
    fanOpen.value = false
  }
})

/// 压在分页器上的层级页：下面的列表不卸载，返回键原样退回。
/// 历史 / 小说 / 排行榜已不在滑动顺序里，只能从入口压进来。
const PUSHED_VIEWS: Partial<Record<MobileScreen, Component>> = {
  tasks: TasksScreen,
  history: HistoryScreen,
  novel: NovelScreen,
  ranking: RankingScreen,
  search: SearchScreen,
}
interface PushedLayer {
  key: number
  view: Component
  props: Record<string, unknown>
}
function layerFromEntry(entry: NavEntry, index: number): PushedLayer | undefined {
  if (entry.screen === 'detail') {
    if (isNovelTarget(entry.target)) {
      return { key: index, view: NovelDetailScreen, props: { novel: entry.target.novel } }
    }
    if (isSearchTarget(entry.target) || entry.target === undefined) {
      return { key: index, view: DetailScreen, props: { detail: undefined } }
    }
    return { key: index, view: DetailScreen, props: { detail: entry.target } }
  }
  if (entry.screen === 'novel' && isSearchTarget(entry.target)) {
    return { key: index, view: NovelScreen, props: { initialKeyword: entry.target.keyword } }
  }
  if (entry.screen === 'search') {
    const keyword = isSearchTarget(entry.target) ? entry.target.keyword : undefined
    return { key: index, view: SearchScreen, props: keyword === undefined ? {} : { initialKeyword: keyword } }
  }
  const view = PUSHED_VIEWS[entry.screen]
  return view === undefined ? undefined : { key: index, view, props: {} }
}
const pushedLayers = computed<PushedLayer[]>(() =>
  stack.value
    .slice(1)
    .map((entry, index) => layerFromEntry(entry, index))
    .filter((layer): layer is PushedLayer => layer !== undefined),
)
const hasPushed = computed(() => pushedLayers.value.length > 0)

function onPushedSearch(keyword: string) {
  if (novelTarget.value !== undefined) {
    searchNovelTag(keyword)
    return
  }
  searchComicTag(keyword)
}

/// 实际挂载的屏：已访问的 + 当前屏左右相邻各一屏。
const mountedScreens = computed(() => {
  const set = new Set(visitedScreens.value)
  const addAt = (index: number) => {
    if (index >= 0 && index < screens.value.length) {
      set.add(screens.value[index])
    }
  }
  addAt(activeIndex.value - 1)
  addAt(activeIndex.value)
  addAt(activeIndex.value + 1)
  return set
})

function switchTo(screen: MobileScreen) {
  if (!isShellScreen(screen)) {
    return
  }
  if (screen !== current.value || hasPushed.value) {
    replace(screen)
  }
}

const { dragX, dragging, settleMs } = usePagerSwipe({
  element: pagerEl,
  count: screens.value.length,
  index: activeIndex,
  enabled: () => !fanOpen.value && !hasPushed.value,
  onCommit: (next) => switchTo(screens.value[next]),
})

// 只交换页面顺序时直接对齐新位置，避免设置页从别的页面滑回来。
const reordered = ref(false)
watch(screens, () => {
  reordered.value = true
})
watch([rootScreen, dragging], ([screen]) => {
  visitedScreens.value.add(screen)
  reordered.value = false
})

const trackStyle = computed(() => ({
  transform: `translate3d(calc(${-activeIndex.value * 100}% + ${dragX.value}px), 0, 0)`,
  transition: dragging.value || reordered.value ? 'none' : `transform ${settleMs}ms cubic-bezier(0.22, 0.8, 0.36, 1)`,
}))

const loginDialogShowing = ref(false)
useOverlayLayer(loginDialogShowing)
// 顶栏角标与任务页共用同一份下载 / 导出任务进度
const { activeCount: activeTaskCount } = useTaskProgress()
const { refreshNotifications } = useNotifications()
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
// 打开设置页时刷新一次通知（账号分组里要显示官方最新一条）
watch(
  () => current.value === 'settings',
  (showing) => {
    if (showing) void refreshNotifications()
  },
)

/// 每日签到：未登录不显示入口；状态未查到（undefined）时也不占位置
const signedToday = ref<boolean>()
const signStatus = ref<SignStatus>()
const signingIn = ref(false)
/// 顶栏入口的连点窗口：200ms 内的重复点按只认第一次，快速连点压不出两层。
/// 按入口分别计时：先点历史再点下载不该被当成连点吞掉
const BAR_TAP_GUARD_MS = 200
const lastBarTapAt = new Map<string, number>()
function barTapAllowed(key: string) {
  const now = performance.now()
  if (now - (lastBarTapAt.get(key) ?? 0) < BAR_TAP_GUARD_MS) {
    return false
  }
  lastBarTapAt.set(key, now)
  return true
}

/// 签到 / 线路是浮层面板：同一时刻只开一个，再点同一个按钮就关掉
type BarPanel = 'sign' | 'line'
const barPanel = ref<BarPanel>()
const signPanelOpen = computed(() => barPanel.value === 'sign')
const linePanelOpen = computed(() => barPanel.value === 'line')
const tasksOpen = computed(() => current.value === 'tasks')
useOverlayLayer(computed(() => !!barPanel.value), closeBarPanel)

function closeBarPanel() {
  barPanel.value = undefined
}

function toggleBarPanel(panel: BarPanel) {
  if (barPanel.value === panel) {
    closeBarPanel()
    return
  }
  barPanel.value = panel
  // 开浮层时收掉任务页：同一时刻只留一个窗体
  if (current.value === 'tasks') {
    pop()
  }
}

/// 历史 / 任务两个压栈入口共用：已在目标页就什么都不做；
/// 两个顶栏页之间来回点时只把当前这一层换掉，不往上叠新层
function goBarScreen(screen: 'history' | 'tasks') {
  if (current.value === screen) {
    return
  }
  if (current.value === 'history' || current.value === 'tasks') {
    stack.value = [...stack.value.slice(0, -1), { screen }]
    return
  }
  if (stack.value.some((entry) => entry.screen === screen)) {
    return
  }
  push(screen)
}

/// 顶栏历史入口：再点一次关闭（与任务页一致），关闭只退回自己这一层
function openHistory() {
  if (!barTapAllowed('history')) {
    return
  }
  closeBarPanel()
  if (current.value === 'history') {
    pop()
    return
  }
  goBarScreen('history')
}

/// 顶栏下载入口：任务页可开可关，关闭只退回自己这一层
function toggleTasks() {
  if (!barTapAllowed('tasks')) {
    return
  }
  closeBarPanel()
  if (current.value === 'tasks') {
    pop()
    return
  }
  goBarScreen('tasks')
}

async function refreshSignStatus() {
  if (store.userProfile === undefined) {
    signedToday.value = undefined
    signStatus.value = undefined
    if (barPanel.value === 'sign') {
      barPanel.value = undefined
    }
    return
  }

  const result = await retryResult(() => commands.getSignStatus())
  if (result.status === 'error') {
    signedToday.value = false
    showError(result.error)
    return
  }
  signStatus.value = result.data
  signedToday.value = result.data.signed_today === true
}

watch(() => store.userProfile, () => void refreshSignStatus(), { immediate: true })

/// 连续/累计天数：接口没给现成字段，就用 record 里的日期算（没有记录就不显示）
const signDays = computed(() => {
  const record = signStatus.value?.record
  if (record === undefined || record.length === 0) {
    return undefined
  }
  const signedDates = new Set<number>()
  for (const week of record) {
    for (const day of week) {
      if (day.signed === true) {
        signedDates.add(Number(day.date))
      }
    }
  }
  if (signedDates.size === 0) {
    return { streak: 0, total: 0 }
  }
  const today = new Date().getDate()
  let streak = 0
  let cursor = signedDates.has(today) ? today : today - 1
  while (signedDates.has(cursor)) {
    streak += 1
    cursor -= 1
  }
  return { streak, total: signedDates.size }
})

async function signInNow() {
  if (signingIn.value) {
    return
  }
  signingIn.value = true
  try {
    const result = await commands.signIn()
    if (result.status === 'error') {
      showError(result.error)
      return
    }

    signedToday.value = true
    message.success(
      result.data.already_signed === true ? t('sign.alreadySigned') : (result.data.msg ?? t('sign.success')),
    )
    // 重新取一次状态，把 record / 天数一起更新；若接口还读到缓存也不能把刚签成功改回去
    await refreshSignStatus()
    signedToday.value = true
    if (signStatus.value !== undefined) {
      signStatus.value = { ...signStatus.value, signed_today: true }
    }
    window.setTimeout(() => {
      if (barPanel.value === 'sign') {
        barPanel.value = undefined
      }
    }, 700)
  } finally {
    signingIn.value = false
  }
}

/// 阅读器浮层：详情里点章节、或之后任何入口设了 store.readerTarget 都会开
const readerShowing = ref(false)

watch(
  () => store.readerTarget,
  (target) => {
    if (target !== undefined) readerShowing.value = true
  },
)
useOverlayLayer(readerShowing)
watch(readerShowing, (value) => {
  if (!value) store.readerTarget = undefined
})

/// 小说阅读器浮层：详情页点章节后由 store.novelReaderTarget 触发
const novelReaderShowing = ref(false)
const pausedNovel = ref<NavEntry>()
watch(
  () => store.novelReaderTarget,
  (target) => {
    if (target !== undefined) {
      pausedNovel.value = undefined
      novelReaderShowing.value = true
    }
  },
)
// 从正文搜索时保留阅读器实例，退出搜索层后回到原来的段落。
const novelPaused = computed(() => !!pausedNovel.value && stack.value.includes(pausedNovel.value))
watch(novelPaused, (paused) => {
  if (!paused) pausedNovel.value = undefined
})
useOverlayLayer(computed(() => novelReaderShowing.value && !novelPaused.value), () => {
  novelReaderShowing.value = false
})
function searchSelection({ kind, keyword }: TextQuery) {
  if (readerShowing.value) readerShowing.value = false
  push(kind === 'novel' ? 'novel' : 'search', { keyword })
  if (novelReaderShowing.value && !novelPaused.value) pausedNovel.value = stack.value[stack.value.length - 1]
}

watch(novelReaderShowing, (value) => {
  if (!value) {
    pausedNovel.value = undefined
    store.novelReaderTarget = undefined
  }
})

/// 浏览器预览没有 Tauri 后端：给一份能渲染外壳的默认配置，真实运行永远走后端
function previewConfig(): Config {
  return {
    username: '',
    password: '',
    autoLogin: false,
    blockedTags: [],
    manualBlockedTags: [],
    downloadDir: '',
    exportDir: '',
    downloadFormat: 'Jpeg',
    dirFmt: '{comicTitle}/{chapterTitle}',
    proxyMode: 'NoProxy',
    proxyHost: '',
    proxyPort: 0,
    enableFileLogger: false,
    chapterConcurrency: 1,
    chapterDownloadIntervalSec: 0,
    imgConcurrency: 1,
    imgDownloadIntervalSec: 0,
    downloadAllFavoritesIntervalSec: 0,
    updateDownloadedComicsIntervalSec: 0,
    apiDomainMode: 'Domain1',
    customApiDomain: '',
    shouldDownloadCover: true,
    splitReader: false,
    windowWidth: 400,
    windowHeight: 800,
    createPdfConcurrency: 1,
    enableMergePdf: false,
    exportSkipMode: 'None',
    language: 'zh-CN',
  }
}

let saveTimer: number | undefined
let lastSavedConfig = ''

async function saveConfigNow() {
  saveTimer = undefined
  if (store.config === undefined) return

  const json = JSON.stringify(store.config)
  if (json === lastSavedConfig) return
  lastSavedConfig = json

  if (!isTauri()) return
  const result = await commands.saveConfig(store.config)
  if (result.status === 'error') {
    lastSavedConfig = ''
    showError(result.error)
    return
  }
  if (current.value === 'settings') {
    message.success(t('app.saveConfigSuccess'))
  }
}

watch(
  () => store.config,
  () => {
    if (store.config === undefined) return
    if (saveTimer !== undefined) window.clearTimeout(saveTimer)
    saveTimer = window.setTimeout(() => void saveConfigNow(), 400)
  },
  { deep: true },
)

onMounted(async () => {
  try {
    store.config = await commands.getConfig()
  } catch (error) {
    console.error(error)
    store.config = previewConfig()
  }
  lastSavedConfig = JSON.stringify(store.config)
  setLocale(store.config.language)

  if (isTauri() && store.config.autoLogin) {
    // 先用持久化的登录态恢复，恢复不了才退回账号密码登录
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
    if (store.config.username !== '' && store.config.password !== '') {
      const result = await commands.login(store.config.username, store.config.password)
      if (result.status === 'error') {
        console.error(result.error)
        return
      }
      markAuthReady()
      store.userProfile = result.data
      message.success(t('app.autoLoginSuccess'))
    }
  }
})

function navigate(screen: MobileScreen, target?: ScreenTarget) {
  push(screen, target)
}

/// 详情里点标签：填进搜索框后回到搜索根屏，由搜索屏自己发起搜索
function searchComicTag(keyword: string) {
  const searchIndex = stack.value.findIndex((entry) => entry.screen === 'search')
  if (searchIndex > 0) {
    stack.value = [...stack.value.slice(0, searchIndex), { screen: 'search', target: { keyword } }]
    return
  }
  if (searchIndex === 0) {
    store.pendingSearch = keyword
    stack.value = stack.value.slice(0, 1)
    return
  }
  push('search', { keyword })
}

/// 小说详情里点标签：压一层小说屏，由它接住关键词搜小说
function searchNovelTag(keyword: string) {
  store.pendingNovelSearch = keyword
  navigate('novel')
}

/// 扇形菜单：5 屏平级，点哪屏就切到哪屏（历史 / 任务 / 详情不在菜单里）
function onFanNavigate(screen: MobileScreen) {
  switchTo(screen)
}
</script>

<template>
  <div v-if="store.config === undefined" class="loading">
    <loading-spinner :size="16" />
    <span>{{ t('mobile.loading') }}</span>
  </div>

  <div v-else class="shell">
    <SelectionMenu @search="searchSelection" />
    <!-- 线路面板的遮罩：压在内容上、顶栏之下，点空白处关面板但顶栏按钮照常可点 -->
    <div v-if="linePanelOpen" class="panel-scrim" @click="closeBarPanel()" />

    <!-- 全站一条顶栏：根屏 / 评论 / 设置 / 任务 / 详情完全一样，返回交给系统返回键 -->
    <header class="top-bar">
      <button class="user" type="button" @click="loginDialogShowing = true">
        <n-avatar
          round
          :size="30"
          :src="store.userProfile?.photo"
          fallback-src="https://cdn-msp.18comic.vip/templates/frontend/airav/img/title-png/more-ms-jm.webp?v=2" />
        <span class="user-name">{{ store.userProfile?.username ?? t('account.notLoggedIn') }}</span>
      </button>

      <div class="bar-actions">
        <!-- 顺序固定：签到 · 历史 · 下载 · 线路；签到/下载/线路是可开可关的窗体，历史是跳页 -->
        <button
          v-if="signedToday !== undefined"
          class="icon-button sign-button"
          :class="signedToday ? 'signed' : 'unsigned'"
          type="button"
          :aria-label="signedToday ? t('mobile.signedTodayButton') : t('sign.button')"
          :title="signedToday ? t('mobile.signedTodayButton') : t('sign.button')"
          @click="toggleBarPanel('sign')">
          <ph-gift :size="20" />
          <span v-if="signedToday === false" class="sign-dot" />
        </button>
        <button
          class="icon-button"
          type="button"
          :aria-label="t('tab.history')"
          :title="t('tab.history')"
          @click="openHistory">
          <ph-clock-counter-clockwise :size="21" />
        </button>
        <span class="task-wrap">
          <button
            class="icon-button"
            :class="{ 'is-open': tasksOpen }"
            type="button"
            :aria-label="t('mobile.tasksTitle')"
            :title="t('mobile.tasksTitle')"
            :aria-expanded="tasksOpen"
            @click="toggleTasks()">
            <ph-download-simple :size="21" />
          </button>
          <span v-if="activeTaskCount > 0" class="task-badge">
            {{ activeTaskCount > 99 ? '99+' : activeTaskCount }}
          </span>
        </span>
        <button
          class="icon-button"
          :class="{ 'is-open': linePanelOpen }"
          type="button"
          :aria-label="t('mobile.lineButton')"
          :title="t('mobile.lineButton')"
          :aria-expanded="linePanelOpen"
          @click="toggleBarPanel('line')">
          <ph-lightning :size="21" />
        </button>
      </div>

      <!-- 线路面板：从顶栏向下弹出，再点线路按钮或点面板外都能关 -->
      <line-panel v-if="linePanelOpen" @close="closeBarPanel()" />
    </header>

    <main class="screen-host">
      <!-- 横向分页与扇形菜单共享顺序 -->
      <div ref="pagerEl" class="pager">
        <div class="track" :class="{ 'is-dragging': dragging }" :style="trackStyle">
          <!-- 屏按 flex 顺序并排，位移只由轨道负责，别在屏上再加一次 -->
          <div v-for="screen in screens" :key="screen" class="slide">
            <screen-page
              v-if="mountedScreens.has(screen)"
              :active="!hasPushed && rootScreen === screen"
              :view="SHELL_SCREEN_COMPONENTS[screen]"
              @navigate="navigate"
              @login="loginDialogShowing = true" />
          </div>
        </div>
      </div>

      <!-- 详情 / 任务 / 历史 / 小说 / 排行榜压在上面：下面的分页器不卸载，返回就是原样 -->
      <div v-if="pushedLayers.length > 0" class="pushed-stack">
        <div
          v-for="(layer, index) in pushedLayers"
          :key="layer.key"
          v-show="index === pushedLayers.length - 1"
          class="pushed">
          <screen-page
            :view="layer.view"
            :active="index === pushedLayers.length - 1"
            :view-props="layer.props"
            @navigate="navigate"
            @search="onPushedSearch" />
        </div>
      </div>
    </main>

    <fan-menu
      v-if="fanMenuEnabled"
      :current="current"
      :screens="screens"
      @navigate="onFanNavigate"
      @open-change="fanOpen = $event" />

    <div v-if="exitHintVisible" class="exit-hint">{{ t('mobile.exitHint') }}</div>

    <div
      v-if="signPanelOpen"
      class="sign-overlay"
      @click.self="closeBarPanel()">
      <div class="sign-sheet" role="dialog" aria-modal="true">
        <div class="sign-head">
          <span class="sign-title">{{ t('mobile.signTitle') }}</span>
          <button class="sign-close" type="button" :aria-label="t('common.cancel')" @click="closeBarPanel()">
            ×
          </button>
        </div>
        <p class="sign-state">
          {{ signedToday ? t('mobile.signedToday') : t('mobile.notSignedToday') }}
        </p>
        <p v-if="signDays !== undefined" class="sign-days">
          {{ t('mobile.signDays', { streak: signDays.streak, total: signDays.total }) }}
        </p>
        <p v-if="signStatus?.event_name" class="sign-event">
          {{ signStatus.event_name }}
          <template v-if="signStatus.currentProgress"> · {{ signStatus.currentProgress }}</template>
        </p>
        <button
          class="sign-action"
          type="button"
          :disabled="signingIn || signedToday === true"
          @click="signInNow">
          {{
            signedToday
              ? t('mobile.signedTodayButton')
              : signingIn
                ? t('mobile.signingIn')
                : t('sign.button')
          }}
        </button>
      </div>
    </div>

    <login-dialog v-model:showing="loginDialogShowing" />
    <mobile-comic-reader
      v-if="store.readerTarget !== undefined"
      v-model:showing="readerShowing"
      :comic="store.readerTarget?.comic"
      :comic-id="store.readerTarget?.comicId"
      :start-chapter="store.readerTarget?.chapterIndex" />
    <mobile-novel-reader
      v-if="store.novelReaderTarget !== undefined"
      v-show="!novelPaused"
      v-model:showing="novelReaderShowing"
      :target="store.novelReaderTarget" />
  </div>
</template>

<style scoped>
.loading {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 14px;
  background: #fff;
  color: #ff7a00;
  font-size: 13px;
}

.shell {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  background: #f5f5f6;
  color: #1f1f1f;
}

.top-bar {
  position: relative;
  z-index: 10;
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  gap: 8px;
  padding: 6px 10px;
  padding-top: calc(6px + env(safe-area-inset-top));
  border-bottom: 1px solid #ececec;
  background: #fff;
}

.user {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 2px 6px 2px 0;
  border: none;
  background: none;
  color: inherit;
}

.user-name {
  max-width: 116px;
  overflow: hidden;
  font-size: 14px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.bar-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

.task-wrap {
  position: relative;
  display: flex;
}

.icon-button {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 38px;
  height: 38px;
  border: none;
  border-radius: 50%;
  background: #f4f4f4;
  color: #444;
}

/* 开着的窗体按钮：和线路面板/签到面板的高亮呼应 */
.icon-button.is-open {
  background: #fff2e6;
  color: #d96200;
}

/* 线路面板遮罩：压在内容上、顶栏之下，只负责「点外面关掉」 */
.panel-scrim {
  position: fixed;
  inset: 0;
  z-index: 9;
  background: transparent;
}

.sign-button {
  position: relative;
}

.sign-button.unsigned {
  background: #fff2e6;
  color: #d96200;
}

.sign-button.signed {
  background: #f4f4f4;
  color: #aaa;
}

.sign-dot {
  position: absolute;
  top: 2px;
  right: 2px;
  width: 8px;
  height: 8px;
  border: 2px solid #fff;
  border-radius: 50%;
  background: #f04438;
  box-sizing: content-box;
}

.sign-overlay {
  position: fixed;
  inset: 0;
  z-index: 80;
  display: flex;
  align-items: flex-end;
  background: rgb(0 0 0 / 32%);
}

.sign-sheet {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
  padding: 14px 16px calc(18px + env(safe-area-inset-bottom));
  border-radius: 16px 16px 0 0;
  background: #fff;
  box-shadow: 0 -4px 18px rgb(0 0 0 / 12%);
}

.sign-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.sign-title {
  font-size: 16px;
  font-weight: 600;
}

.sign-close {
  width: 30px;
  height: 30px;
  border: none;
  border-radius: 50%;
  background: #f3f3f3;
  color: #666;
  font-size: 18px;
  line-height: 30px;
}

.sign-state {
  margin: 0;
  color: #333;
  font-size: 14px;
}

.sign-days,
.sign-event {
  margin: 0;
  color: #888;
  font-size: 12px;
}

.sign-action {
  margin-top: 6px;
  padding: 10px 0;
  border: none;
  border-radius: 999px;
  background: #ff7a00;
  color: #fff;
  font-size: 14px;
  font-weight: 600;
}

.sign-action:disabled {
  background: #f0f0f0;
  color: #999;
}

.task-badge {
  position: absolute;
  top: -1px;
  right: -1px;
  min-width: 18px;
  padding: 0 4px;
  border: 2px solid #fff;
  border-radius: 999px;
  background: #ff7a00;
  color: #fff;
  font-size: 10px;
  font-weight: 600;
  line-height: 14px;
  text-align: center;
  box-sizing: content-box;
}

.screen-host {
  position: relative;
  flex: 1;
  overflow: hidden;
}

/* 横向分页：轨道自己位移，每屏各自滚动 */
.pager {
  position: absolute;
  inset: 0;
  overflow: hidden;
}

.track {
  display: flex;
  height: 100%;
}

/* 只在跟手拖动时提升为合成层：常驻会让整个 5 屏轨道变成一个巨大的图层 */
.track.is-dragging {
  will-change: transform;
}

.slide {
  flex: 0 0 100%;
  height: 100%;
  min-width: 0;
}

/* 详情 / 任务：盖住分页器，返回时下面原样保留 */
.pushed-stack {
  position: absolute;
  inset: 0;
  z-index: 2;
}

.pushed {
  position: absolute;
  inset: 0;
  background: #f5f5f6;
}

.exit-hint {
  position: fixed;
  left: 50%;
  bottom: calc(88px + env(safe-area-inset-bottom));
  padding: 8px 16px;
  border-radius: 999px;
  background: rgb(0 0 0 / 75%);
  color: #fff;
  font-size: 13px;
  pointer-events: none;
  transform: translateX(-50%);
  z-index: 60;
}
</style>
