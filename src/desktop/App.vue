<script setup lang="ts">
import FavoriteTagPanel from '../components/FavoriteTagPanel.vue'
// 桌面外壳：保持原有 naive-ui 提供器与阅读器窗口分流
import { computed, onScopeDispose, watch } from 'vue'
import { useStore } from '../store.ts'
import AppContent from '../AppContent.vue'
import ReaderWindow from '../reader/ReaderWindow.vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import {
  GlobalThemeOverrides,
  NConfigProvider,
  NDialogProvider,
  NMessageProvider,
  NModalProvider,
  NNotificationProvider,
  zhCN,
  zhTW,
} from 'naive-ui'
import { locale } from '../i18n.ts'

/// naive-ui 自己的文案（分页、日期、空状态等）跟着语言走
const naiveLocale = computed(() => ({ 'zh-CN': zhCN, 'zh-TW': zhTW })[locale.value])

/// 阅读器独立窗口只渲染阅读页，其余窗口渲染主界面
const isReaderWindow = getCurrentWindow().label === 'reader'

// 挂在文档根节点，覆盖独立阅读器和传送到 body 的弹层。
document.documentElement.classList.add('desktop-app')
onScopeDispose(() => document.documentElement.classList.remove('desktop-app'))

const store = useStore()
store.useDesktopReader()

// 主窗口切换账号时，关闭独立阅读器中属于旧账号的标签选择。
const accountKey = 'favoriteTags:session'
if (isReaderWindow) {
  const resetReader = (event: StorageEvent) => {
    if (event.key === accountKey) store.userProfile = undefined
  }
  window.addEventListener('storage', resetReader)
  onScopeDispose(() => window.removeEventListener('storage', resetReader))
} else {
  // 右键菜单等弹层会传送到 body，和主界面使用相同的中文字形。
  const root = document.documentElement
  const initialLang = root.lang
  root.classList.add('desktop-main')
  watch(locale, (lang) => { root.lang = lang }, { immediate: true })
  onScopeDispose(() => {
    root.classList.remove('desktop-main')
    root.lang = initialLang
  })
  watch(() => store.userProfile?.uid, () => {
    try {
      localStorage.setItem(accountKey, String(Date.now()))
    } catch {
      // 阅读器打开收藏菜单时仍会主动确认登录账号。
    }
  })
}

const themeOverrides: GlobalThemeOverrides = {
  common: {
    primaryColor: '#FF7A00',
    primaryColorHover: '#FFB152',
    primaryColorPressed: '#D96200',
    primaryColorSuppl: '#FFB152',
    borderRadius: '8px',
    borderRadiusSmall: '6px',
    heightMedium: '32px',
  },
  Button: {
    paddingSmall: '0 8px',
    paddingMedium: '0 12px',
  },
  Radio: {
    buttonColorActive: '#FF7A00',
    buttonTextColorActive: '#FFF',
  },
  Dropdown: {
    borderRadius: '5px',
    padding: '6px 2px',
    optionColorHover: '#FFF2E6',
    optionTextColorHover: '#BC500B',
    optionHeightMedium: '36px',
  },
}

// 独立阅读窗口保留原有配色和排版。
if (!isReaderWindow) {
  themeOverrides.common = {
    ...themeOverrides.common,
    fontFamily: 'var(--shelf-font)',
    textColor1: '#272a30',
    textColor2: '#3e424a',
    textColor3: '#757b84',
    placeholderColor: '#989da6',
    borderColor: '#e1e3e7',
    dividerColor: '#ededef',
    hoverColor: '#f5f6f7',
    primaryColorHover: '#ff902e',
    primaryColorSuppl: '#ff902e',
    boxShadow2: '0 4px 20px #22263214, 0 1px 4px #2226320a',
  }
  themeOverrides.Dropdown = {
    ...themeOverrides.Dropdown,
    borderRadius: '10px',
    padding: '5px',
    optionColorActive: '#fff1e4',
    optionTextColorActive: '#b74e08',
    optionHeightMedium: '34px',
  }
}
</script>

<template>
  <n-config-provider :theme-overrides="themeOverrides" :locale="naiveLocale">
    <n-modal-provider>
      <n-notification-provider placement="bottom-right" :max="3">
        <n-message-provider placement="bottom" :max="3">
          <n-dialog-provider>
            <!-- 阅读窗口整体跟着语言重挂；主界面只在页签内容上挂 key -->
            <reader-window v-if="isReaderWindow" :key="locale" />
            <app-content v-else />
            <FavoriteTagPanel />
          </n-dialog-provider>
        </n-message-provider>
      </n-notification-provider>
    </n-modal-provider>
  </n-config-provider>
</template>

<style>
html.desktop-main {
  --shelf-font: 'Segoe UI', 'Microsoft YaHei UI', 'Microsoft YaHei', 'PingFang SC', system-ui, sans-serif;
}

html.desktop-main:lang(zh-TW) {
  --shelf-font: 'Segoe UI', 'Microsoft JhengHei UI', 'Microsoft JhengHei', 'PingFang TC', system-ui, sans-serif;
}

html.desktop-main body,
html.desktop-main :is(button, input, select, textarea) {
  font-family: var(--shelf-font);
}

html.desktop-app,
html.desktop-app * {
  scrollbar-width: none;
}

html.desktop-app::-webkit-scrollbar,
html.desktop-app *::-webkit-scrollbar,
html.desktop-app .n-scrollbar-rail {
  display: none !important;
}
</style>
