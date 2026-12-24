<script setup lang="ts">
import { PhX } from '@phosphor-icons/vue'
import { useI18n } from '../i18n.ts'
import { themes, type Appearance } from './novelAppearance.ts'

defineProps<{ value: Appearance; mobile?: boolean }>()
const emit = defineEmits<{ change: [value: Partial<Appearance>]; close: [] }>()
const { t } = useI18n()
const controls = [
  { key: 'size', min: 14, max: 32, step: 1 },
  { key: 'spacing', min: 1.4, max: 2.4, step: 0.1 },
] as const
</script>

<template>
  <div class="layout-mask" :class="{ mobile }" @click.self="emit('close')">
    <section role="dialog" :aria-label="t('novel.layout')" @keydown.esc.stop="emit('close')">
      <header>
        {{ t('novel.layout') }}
        <button type="button" :aria-label="t('desktop.close')" @click="emit('close')"><PhX :size="18" /></button>
      </header>
      <div class="palettes">
        <button
          v-for="item in themes"
          :key="item"
          type="button"
          :class="item"
          :aria-pressed="value.theme === item"
          @click="emit('change', { theme: item })">
          {{ t(`novel.${item}`) }}
        </button>
      </div>
      <div v-for="{ key, min, max, step } in controls" :key="key" class="control">
        <span>{{ t(`novel.${key}`) }}</span>
        <button
          type="button"
          :disabled="value[key] <= min"
          :aria-label="t(`novel.${key}`) + ' −'"
          @click="emit('change', { [key]: +(value[key] - step).toFixed(1) })">
          −
        </button>
        <output>{{ key === 'spacing' ? value[key].toFixed(1) : value[key] + ' px' }}</output>
        <button
          type="button"
          :disabled="value[key] >= max"
          :aria-label="t(`novel.${key}`) + ' +'"
          @click="emit('change', { [key]: +(value[key] + step).toFixed(1) })">
          +
        </button>
      </div>
    </section>
  </div>
</template>

<style scoped>
.layout-mask {
  position: fixed;
  inset: 0;
  z-index: 55;
}
section {
  position: absolute;
  top: 44px;
  right: 12px;
  width: min(300px, calc(100% - 24px));
  box-sizing: border-box;
  max-height: calc(100% - 52px);
  overflow: auto;
  color: var(--novel-text);
  background: var(--novel-bg);
  background: color-mix(in srgb, var(--novel-bg) 89%, var(--novel-text));
  border: 1px solid #8884;
  border-radius: 16px;
  padding: 10px 18px 16px;
  font-size: 14px;
  box-shadow: 0 6px 26px #0002;
}
.mobile section {
  top: auto;
  right: 0;
  bottom: 0;
  width: 100%;
  max-height: 96%;
  border-radius: 20px 20px 0 0;
  padding-bottom: calc(16px + env(safe-area-inset-bottom));
}
header,
.control,
.palettes {
  display: flex;
  align-items: center;
  gap: 12px;
}
header {
  justify-content: space-between;
  font-weight: 600;
  font-size: 16px;
}
button {
  display: grid;
  place-items: center;
  background: transparent;
  color: inherit;
  border: none;
  height: 42px;
  min-width: 42px;
  border-radius: 10px;
  cursor: pointer;
  touch-action: manipulation;
}
button:disabled {
  opacity: 0.32;
  cursor: default;
}
button:active:not(:disabled) {
  opacity: 0.65;
}
.palettes {
  margin: 12px 0 16px;
}
.palettes button {
  flex: 1;
  border: 1px solid #8885;
}
.black {
  color: #ddd;
  background: #000;
}
.paper {
  color: #40362b;
  background: #f4ecd9;
}
button[aria-pressed='true'] {
  outline: 2px solid #ff7900;
  outline-offset: 2px;
}
.control {
  margin-top: 8px;
}
.control span {
  margin-right: auto;
}
.control button {
  background: #8882;
  font-size: 22px;
}
output {
  width: 50px;
  text-align: center;
  font-variant-numeric: tabular-nums;
}
</style>
