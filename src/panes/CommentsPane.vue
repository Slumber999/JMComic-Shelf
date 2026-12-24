<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { openComicDetail } from '../openComicDetail.ts'
import { NButton, NIcon, NInput, NPopover, NSwitch } from 'naive-ui'
import type { Comment } from '../bindings.ts'
import { PhChatCircleDots, PhShieldSlash, PhX } from '@phosphor-icons/vue'
import LoadingSpinner from '../components/LoadingSpinner.vue'
import { useStore } from '../store.ts'
import { useI18n } from '../i18n.ts'
import CommentList from '../comments/CommentList.vue'
import { useCommentFeed } from '../comments/useCommentFeed.ts'
import { useCommentKeywords } from '../commentBlock.ts'

const store = useStore()
const { t } = useI18n()

const { comments, blockedCount, loading, failed, paused, hasMore, myMode, loadMore, refresh } = useCommentFeed(40, true)
const { keywords, blockHighFreq, setBlockHighFreq, addKeyword, removeKeyword } = useCommentKeywords()
const blockSettingsShowing = ref<boolean>(false)
const keywordInput = ref<string>('')

function toggleMyMode() {
  if (loading.value || (!myMode.value && !store.userProfile)) return
  myMode.value = !myMode.value
  void refresh()
}

const headerTitle = computed(() => (myMode.value ? t('comments.mine') : t('comments.titlePlain')))

/// 输入框里的文字加进共享关键词后清空；重复关键词由 addKeyword 自己忽略
function submitKeyword(): void {
  addKeyword(keywordInput.value)
  keywordInput.value = ''
}

const jumping = ref<number>()

/// 点一条评论：跳到它所属漫画的章节详情页
async function openComic(aid: string | undefined) {
  const comicId = Number(aid)
  if (aid === undefined || aid === '' || !Number.isFinite(comicId) || comicId <= 0) {
    return
  }

  jumping.value = comicId
  await openComicDetail(comicId)
  if (jumping.value === comicId) jumping.value = undefined
}

/// 条目悬停提示：点它会跳到这本漫画
function jumpTitle(comment: Comment): string {
  return t('comments.jumpTitle', { aid: comment.AID ?? '' })
}

// 只在第一次切进评论页时加载。切换页面保留列表和游标。
let started = false
watch(
  () => store.currentTabName,
  (name) => {
    if (name === 'comments' && !started) {
      started = true
      void loadMore()
    }
  },
  { immediate: true },
)
</script>

<template>
  <div class="h-full flex flex-col">
    <div class="flex items-center gap-2 box-border px-2 pt-2 select-none">
      <n-icon size="18">
        <PhChatCircleDots />
      </n-icon>
      <span class="text-sm text-gray-500">{{ headerTitle }}</span>
      <span class="text-xs text-gray-500">{{ t('comments.shownCount', { count: comments.length }) }}</span>
      <span v-if="blockedCount > 0" class="text-xs text-gray-500">
        {{ t('comments.blockedCount', { count: blockedCount }) }}
      </span>

      <n-button
        class="ml-auto"
        size="small"
        :type="myMode ? 'primary' : 'default'"
        :disabled="store.userProfile === undefined"
        @click="toggleMyMode">
        {{ t('comments.mine') }}
      </n-button>

      <!-- 屏蔽设置放在刷新左侧：关键词存在本地，改动即时重新过滤 -->
      <n-popover v-model:show="blockSettingsShowing" trigger="click" placement="bottom-end" raw>
        <template #trigger>
          <n-button size="small" quaternary :title="t('comments.block.open')">
            <template #icon>
              <n-icon size="16">
                <PhShieldSlash />
              </n-icon>
            </template>
            {{ t('comments.block.button') }}
          </n-button>
        </template>
        <div class="flex w-80 flex-col gap-2 rounded-md bg-white p-3 shadow-lg">
          <div class="text-sm font-medium">{{ t('comments.block.title') }}</div>
          <div class="flex items-center gap-2">
            <n-input
              v-model:value="keywordInput"
              size="small"
              :placeholder="t('comments.block.placeholder')"
              @keyup.enter="submitKeyword" />
            <n-button size="small" type="primary" :disabled="keywordInput.trim() === ''" @click="submitKeyword">
              {{ t('comments.block.add') }}
            </n-button>
          </div>
          <div class="flex items-center justify-between rounded bg-gray-1 px-2 py-1">
            <span class="text-xs">{{ t('comments.block.blockHighFreq') }}</span>
            <n-switch :value="blockHighFreq" size="small" @update:value="setBlockHighFreq" />
          </div>
          <div class="flex max-h-64 flex-col gap-1 overflow-auto">
            <div v-for="keyword in keywords" :key="keyword" class="flex items-center gap-2 rounded bg-gray-1 px-2 py-1">
              <span class="flex-1 truncate text-sm" :title="keyword">{{ keyword }}</span>
              <n-button
                size="tiny"
                quaternary
                type="error"
                :title="t('comments.block.remove')"
                @click="removeKeyword(keyword)">
                <template #icon>
                  <n-icon size="14">
                    <PhX />
                  </n-icon>
                </template>
              </n-button>
            </div>
          </div>
          <div class="text-xs text-gray-500">{{ t('comments.block.hint') }}</div>
        </div>
      </n-popover>

      <n-button size="small" :loading="loading" @click="refresh">{{ t('common.refresh') }}</n-button>
    </div>

    <div v-if="loading && comments.length === 0" class="flex flex-col items-center gap-3 py-16 text-orange">
      <loading-spinner :size="14" />
      <span class="text-sm text-gray-500">{{ t('comments.loading') }}</span>
    </div>

    <div v-else-if="comments.length === 0 && !failed && !paused" class="py-16 text-center text-sm text-gray-500">
      {{ blockedCount > 0 ? t('comments.blockedEmpty', { count: blockedCount }) : t('comments.empty') }}
    </div>

    <comment-list
      v-else
      :comments="comments"
      list-class="flex-1 overflow-auto px-2 py-1"
      item-class="cursor-pointer rounded-md px-2 py-2 hover:bg-gray-1"
      :jumping="jumping"
      :title-of="jumpTitle"
      show-aid
      @open-comic="openComic" />

    <div class="mt-auto flex flex-col items-center gap-1 box-border p-2 pt-0">
      <span v-if="failed" class="text-xs text-orange">
        {{ t('mobile.loadMoreFailedApi', { api: t('tab.comments') }) }}
      </span>
      <span v-else-if="paused" class="text-xs text-gray-500">{{ t('comments.scanPaused') }}</span>
      <n-button v-if="hasMore" size="small" quaternary :loading="loading" :disabled="loading" @click="loadMore">
        {{ failed ? t('common.retry') : paused ? t('comments.continueLoading') : t('comments.loadMore') }}
      </n-button>
      <span v-else-if="comments.length > 0" class="text-xs text-gray-400">{{ t('comments.noMore') }}</span>
    </div>
  </div>
</template>
