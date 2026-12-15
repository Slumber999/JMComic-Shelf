<script setup lang="ts">
import { ref } from 'vue'
import { PhClockCounterClockwise } from '@phosphor-icons/vue'
import { useI18n } from '../../../i18n.ts'
import { useOverlayLayer } from '../../useNavStack.ts'

/// 搜索框获得焦点时在正下方展开的历史面板：点一条就填回搜索框再搜，右侧可单条删除
defineProps<{ items: string[] }>()
const emit = defineEmits<{ select: [value: string]; remove: [value: string]; clear: [] }>()

const { t } = useI18n()
const methodsOpen = ref(false)
useOverlayLayer(methodsOpen)
</script>

<template>
  <div class="history">
    <div class="head">
      <ph-clock-counter-clockwise :size="13" class="icon" />
      <span class="title">{{ t('search.history') }}</span>
      <button class="title method" type="button" @click="methodsOpen = true">
        {{ t('search.methods') }}
      </button>
      <button class="clear" type="button" @click="emit('clear')">
        {{ t('search.clearHistory') }}
      </button>
    </div>
    <div class="list">
      <div v-for="item in items" :key="item" class="row">
        <button class="text" type="button" @click="emit('select', item)">{{ item }}</button>
        <button
          class="remove"
          type="button"
          :aria-label="t('search.removeHistory')"
          @click="emit('remove', item)">
          ×
        </button>
      </div>
    </div>
    <teleport to="body">
      <div v-if="methodsOpen" class="method-mask" @click.self="methodsOpen = false">
        <section class="method-dialog">
          <h3 class="method-title">{{ t('search.methodsTitle') }}</h3>
          <div class="method-item">
            <div class="method-name">{{ t('search.methodIncludeTitle') }}</div>
            <div class="method-example">{{ t('search.methodIncludeExample') }}</div>
            <div class="method-desc">{{ t('search.methodIncludeDesc') }}</div>
          </div>
          <div class="method-item">
            <div class="method-name">{{ t('search.methodExcludeTitle') }}</div>
            <div class="method-example">{{ t('search.methodExcludeExample') }}</div>
            <div class="method-desc">{{ t('search.methodExcludeDesc') }}</div>
          </div>
          <div class="method-item">
            <div class="method-name">{{ t('search.methodOrTitle') }}</div>
            <div class="method-example">{{ t('search.methodOrExample') }}</div>
            <div class="method-desc">{{ t('search.methodOrDesc') }}</div>
          </div>
          <button class="method-close" type="button" @click="methodsOpen = false">
            {{ t('search.methodsClose') }}
          </button>
        </section>
      </div>
    </teleport>
  </div>
</template>

<style scoped>
.history {
  display: flex;
  flex-direction: column;
  max-height: 42vh;
  overflow: hidden;
  border: 1px solid #eee;
  border-radius: 12px;
  background: #fff;
  box-shadow: 0 6px 18px rgb(0 0 0 / 8%);
}

.head {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 10px;
  border-bottom: 1px solid #f2f2f2;
}

.icon {
  flex: 0 0 auto;
  color: #bbb;
}

.title {
  color: #888;
  font-size: 12px;
}

.clear {
  margin-left: auto;
  padding: 2px 4px;
  border: none;
  background: none;
  color: #d96200;
  font-size: 12px;
}

.list {
  overflow-y: auto;
}

.row {
  display: flex;
  align-items: center;
  border-bottom: 1px solid #f7f7f7;
}

.row:last-child {
  border-bottom: none;
}

.text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  padding: 10px 12px;
  border: none;
  background: none;
  color: #333;
  font-size: 13px;
  text-align: left;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.text:active {
  background: #fafafa;
}

.remove {
  flex: 0 0 auto;
  padding: 0 12px;
  border: none;
  background: none;
  color: #bbb;
  font-size: 16px;
  line-height: 1;
}

.title.method {
  padding: 2px 4px;
  border: none;
  background: none;
  font-size: 12px;
  line-height: 1.2;
}

.method-mask {
  position: fixed;
  inset: 0;
  z-index: 90;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
  background: rgb(0 0 0 / 45%);
}

.method-dialog {
  width: 100%;
  max-width: 340px;
  padding: 18px 18px 16px;
  border-radius: 16px;
  background: #fff;
}

.method-title {
  margin: 0 0 14px;
  color: #222;
  font-size: 15px;
  font-weight: 600;
  text-align: center;
}

.method-item {
  margin-bottom: 12px;
}

.method-name {
  color: #333;
  font-size: 13px;
  font-weight: 600;
}

.method-example {
  margin-top: 4px;
  color: #d96200;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.2px;
}

.method-desc {
  margin-top: 3px;
  color: #777;
  font-size: 12px;
  line-height: 1.5;
}

.method-close {
  width: 100%;
  min-height: 44px;
  margin-top: 4px;
  border: none;
  border-radius: 999px;
  background: #ff7a00;
  color: #fff;
  font-size: 13px;
}
</style>
