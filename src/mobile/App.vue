<script setup lang="ts">
import { useOverlayLayer } from './useNavStack.ts'
import { useTagLibrary } from '../search/useFavoriteTags.ts'
import FavoriteTagPanel from '../components/FavoriteTagPanel.vue'
import { computed } from 'vue'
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
import MobileShell from './MobileShell.vue'
import { locale } from '../i18n.ts'

const tagLibrary = useTagLibrary()
useOverlayLayer(
  computed({
    get: () => !!tagLibrary.panel,
    set: (open) => {
      if (!open) tagLibrary.panel = undefined
    },
  }),
)

/// 移动外壳也要有一层 naive-ui 提供器：设置面板、登录弹窗与错误通知都依赖它们
const naiveLocale = computed(() => ({ 'zh-CN': zhCN, 'zh-TW': zhTW })[locale.value])

const themeOverrides: GlobalThemeOverrides = {
  common: {
    primaryColor: '#FF7A00',
    primaryColorHover: '#FFB152',
    primaryColorPressed: '#D96200',
    primaryColorSuppl: '#FFB152',
    borderRadius: '4px',
    borderRadiusSmall: '3px',
    heightMedium: '32px',
  },
  Button: {
    paddingSmall: '0 8px',
    paddingMedium: '0 12px',
  },
}
</script>

<template>
  <n-config-provider :theme-overrides="themeOverrides" :locale="naiveLocale">
    <n-modal-provider>
      <n-notification-provider placement="bottom-right" :max="3">
        <n-message-provider :closable="true">
          <n-dialog-provider>
            <mobile-shell />
            <FavoriteTagPanel mobile />
          </n-dialog-provider>
        </n-message-provider>
      </n-notification-provider>
    </n-modal-provider>
  </n-config-provider>
</template>

<style>
/* 关闭按钮只作为滑动的程序化入口，不给用户看 */
.n-message .n-base-close,
.n-notification .n-base-close {
  opacity: 0;
  pointer-events: none;
}
</style>
