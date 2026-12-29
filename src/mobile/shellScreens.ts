import type { Component } from 'vue'
import {
  PhBookmarkSimple,
  PhChatCircleDots,
  PhGearSix,
  PhHardDrives,
  PhMagnifyingGlass,
} from '@phosphor-icons/vue'
import SearchScreen from './screens/SearchScreen.vue'
import FavoriteScreen from './screens/FavoriteScreen.vue'
import LocalScreen from './screens/LocalScreen.vue'
import CommentsScreen from './screens/CommentsScreen.vue'
import SettingsScreen from './screens/SettingsScreen.vue'
export type ShellScreen = 'search' | 'favorite' | 'local' | 'comments' | 'settings'

export const SHELL_SCREEN_COMPONENTS: Record<ShellScreen, Component> = {
  search: SearchScreen,
  favorite: FavoriteScreen,
  local: LocalScreen,
  comments: CommentsScreen,
  settings: SettingsScreen,
}

/// 标题 / 图标按页面标识读取，排序交给用户布局。
export const SHELL_SCREEN_META: Record<ShellScreen, { labelKey: string; icon: Component }> = {
  search: { labelKey: 'tab.search', icon: PhMagnifyingGlass },
  favorite: { labelKey: 'tab.favorite', icon: PhBookmarkSimple },
  local: { labelKey: 'tab.downloaded', icon: PhHardDrives },
  comments: { labelKey: 'tab.comments', icon: PhChatCircleDots },
  settings: { labelKey: 'mobile.menuSettings', icon: PhGearSix },
}

export function isShellScreen(screen: string): screen is ShellScreen {
  return Object.prototype.hasOwnProperty.call(SHELL_SCREEN_COMPONENTS, screen)
}
