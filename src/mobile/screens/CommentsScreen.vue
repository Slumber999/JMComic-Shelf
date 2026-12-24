<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { PhShieldSlash } from '@phosphor-icons/vue'
import type { Comment } from '../../bindings.ts'
import { useI18n } from '../../i18n.ts'
import { useStore } from '../../store.ts'
import { useCommentFeed, type CommentFeedSnapshot } from '../../comments/useCommentFeed.ts'
import CommentBlockSheet from '../components/CommentBlockSheet.vue'
import PullRefreshBar from '../components/PullRefreshBar.vue'
import { clearListCache, readListCache, writeListCache } from '../listCache.ts'
import { usePullRefresh } from '../usePullRefresh.ts'
import { useScreenScroll } from '../useScrollHost.ts'
import type { DetailTarget, MobileScreen } from '../useNavStack.ts'

/// 已加载的评论 + 位置记在模块级缓存里：从详情返回时不用重拉第一页
interface CommentsCache extends CommentFeedSnapshot {
  scrollTop: number
}

const CACHE_KEY = 'comments'
const cache = readListCache<CommentsCache>(CACHE_KEY)

const { t } = useI18n()
const store = useStore()
const { host, scrollToTop } = useScreenScroll()
const emit = defineEmits<{ navigate: [screen: MobileScreen, detail?: DetailTarget] }>()

const blockSettingsShowing = ref(false)
const {
  comments: visibleComments,
  blockedCount,
  total,
  myMode,
  loading,
  failed,
  paused,
  hasMore,
  loadMore,
  refresh: resetFeed,
  snapshot,
} = useCommentFeed(15, false, cache)

function openComic(comment: Comment) {
  const aid = comment.AID
  if (aid === undefined || aid === '') return
  const comicId = Number(aid)
  // 禁漫号 0（上传者撤销 / 官方删除）没有可进的页面，直接忽略，不导航也不报错
  if (!Number.isFinite(comicId) || comicId <= 0) return
  emit('navigate', 'detail', { comicId, title: `JM${aid}` })
}

function toggleMyMode() {
  if (!store.userProfile || loading.value) return
  myMode.value = !myMode.value
  void refresh()
}

function refresh() {
  clearListCache(CACHE_KEY)
  scrollToTop()
  return resetFeed()
}

const { pullDistance, refreshing } = usePullRefresh(refresh)

onMounted(async () => {
  if (!cache || !cache.page) {
    void loadMore()
    return
  }
  await nextTick()
  host?.value?.scrollTo({ top: cache.scrollTop })
})

onBeforeUnmount(() => {
  if (!myMode.value) {
    writeListCache<CommentsCache>(CACHE_KEY, { ...snapshot(), scrollTop: host?.value?.scrollTop ?? 0 })
  }
})
</script>

<template>
  <section class="screen">
    <pull-refresh-bar :distance="pullDistance" :refreshing="refreshing" />

    <div class="head">
      <p class="count">
        {{ myMode ? t('comments.mineTitle') : t('comments.title', { count: total }) }}
        <span v-if="blockedCount > 0" class="blocked">· {{ t('comments.blockedCount', { count: blockedCount }) }}</span>
      </p>
      <button
        class="mine-button"
        :class="{ active: myMode }"
        type="button"
        :disabled="loading || store.userProfile === undefined"
        @click="toggleMyMode">
        {{ t('comments.mine') }}
      </button>
      <button
        class="block-button"
        type="button"
        :aria-label="t('comments.block.open')"
        :title="t('comments.block.open')"
        @click="blockSettingsShowing = true">
        <ph-shield-slash :size="20" />
      </button>
    </div>

    <p v-if="loading && visibleComments.length === 0" class="hint">{{ t('comments.loading') }}</p>
    <p v-else-if="!failed && !paused && visibleComments.length === 0 && blockedCount > 0" class="hint">
      {{ t('comments.blockedEmpty', { count: blockedCount }) }}
    </p>
    <p v-else-if="!failed && !paused && visibleComments.length === 0" class="hint">{{ t('comments.empty') }}</p>

    <div class="list">
      <button
        v-for="comment in visibleComments"
        :key="comment.CID"
        class="comment"
        type="button"
        @click="openComic(comment)">
        <div class="head">
          <span class="name">{{ comment.nickname ?? comment.username ?? '—' }}</span>
          <span class="time">{{ comment.addtime ?? '' }}</span>
        </div>
        <p class="content">{{ comment.content ?? '' }}</p>
        <div class="foot">
          <span v-if="comment.AID" class="aid">JM{{ comment.AID }}</span>
          <span v-if="comment.likes" class="likes">♥ {{ comment.likes }}</span>
        </div>
      </button>
    </div>

    <p v-if="failed" class="notice">{{ t('mobile.loadMoreFailedApi', { api: t('tab.comments') }) }}</p>
    <p v-else-if="paused" class="notice">{{ t('comments.scanPaused') }}</p>
    <button
      v-if="hasMore && (!loading || visibleComments.length)"
      class="load-more"
      type="button"
      :disabled="loading"
      @click="loadMore">
      {{
        loading
          ? t('mobile.loading')
          : failed
            ? t('common.retry')
            : paused
              ? t('comments.continueLoading')
              : t('comments.loadMore')
      }}
    </button>
    <p v-else-if="!hasMore && visibleComments.length > 0" class="no-more">{{ t('comments.noMore') }}</p>

    <comment-block-sheet v-model:showing="blockSettingsShowing" />
  </section>
</template>

<style scoped>
.screen {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px;
}

.head {
  display: flex;
  align-items: center;
  gap: 8px;
}

.count {
  flex: 1;
  min-width: 0;
  margin: 0;
  color: #888;
  font-size: 12px;
  line-height: 1.5;
}

.blocked {
  color: #d96200;
}

.mine-button {
  flex: 0 0 auto;
  padding: 4px 10px;
  border: 1px solid #e5e5e5;
  border-radius: 999px;
  background: #fff;
  color: #666;
  font-size: 12px;
}

.mine-button.active {
  border-color: #ff7a00;
  background: #fff9f3;
  color: #d96200;
}

.mine-button:disabled {
  opacity: 0.5;
}

.block-button {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: center;
  width: 38px;
  height: 38px;
  border: none;
  border-radius: 50%;
  background: #f4f4f4;
  color: #444;
}

.hint {
  margin: 0;
  padding: 40px 0;
  color: #888;
  font-size: 13px;
  text-align: center;
}

.list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.comment {
  display: flex;
  flex-direction: column;
  gap: 6px;
  width: 100%;
  padding: 12px;
  border: none;
  border-radius: 12px;
  background: #fff;
  color: inherit;
  text-align: left;
}

.comment:active {
  background: #fafafa;
}

.name {
  overflow: hidden;
  font-size: 13px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.time {
  margin-left: auto;
  color: #aaa;
  font-size: 11px;
}

.content {
  display: -webkit-box;
  overflow: hidden;
  margin: 0;
  color: #444;
  font-size: 13px;
  line-height: 1.5;
  white-space: pre-wrap;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 4;
}

.foot {
  display: flex;
  gap: 10px;
  color: #bbb;
  font-size: 11px;
}

.aid {
  color: #d96200;
}

.likes {
  margin-left: auto;
}

.notice {
  margin: 0;
  color: #d96200;
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
}

.no-more {
  margin: 0;
  color: #aaa;
  font-size: 12px;
  line-height: 1.5;
  text-align: center;
}

.load-more {
  align-self: center;
  margin-top: 4px;
  padding: 8px 22px;
  border: 1px solid #ffd0a6;
  border-radius: 999px;
  background: #fff;
  color: #d96200;
  font-size: 13px;
}

.load-more:disabled {
  border-color: #eee;
  color: #aaa;
}
</style>
