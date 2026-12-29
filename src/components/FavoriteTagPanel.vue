<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { NModal, NDropdown, NButton, NSpin, useMessage } from 'naive-ui'
import { PhCheck, PhX } from '@phosphor-icons/vue'
import { commands } from '../bindings.ts'
import { useI18n } from '../i18n.ts'
import { useTagLibrary, tagPickerGroups, type TagPanel } from '../search/useFavoriteTags.ts'

const props = defineProps<{ mobile?: boolean }>()
const library = useTagLibrary()
const { t } = useI18n()
const message = useMessage()
const loading = ref(false)
const failed = ref(false)
const groups = ref<ReturnType<typeof tagPickerGroups>>([])
const choices = computed(() => groups.value.flatMap(group => group.items))
const selected = ref<string[]>([])
const initial = ref<string[]>([])
const quick = computed(() => (library.panel?.kind === 'quick' ? library.panel : undefined))
const changed = computed(() =>
  choices.value.filter((tag) => selected.value.includes(tag) !== initial.value.includes(tag)),
)

function close() {
  if (!library.saving) library.panel = undefined
}

async function loadChoices(panel: Extract<TagPanel, { kind: 'picker' }>) {
  const { comicId, author, tags } = panel
  // 详情页和本地漫画已有完整数据。只有漫画 ID 的独立阅读器按需补齐作者。
  if (tags && author?.length) return tagPickerGroups(author, tags)
  if (!author?.length) {
    const detail = await commands.getComic(comicId)
    if (detail.status === 'ok') return tagPickerGroups(detail.data.author ?? [], detail.data.tags ?? [])
    if (tags?.length) return tagPickerGroups([], tags)
  }
  const result = await commands.getComicTags(comicId)
  if (result.status === 'error') throw result.error
  return tagPickerGroups(author ?? [], result.data)
}

async function prepare() {
  const panel = library.panel
  if (!panel) return
  failed.value = false
  loading.value = true
  groups.value = []
  selected.value = initial.value = []
  try {
    if (panel.kind === 'quick') {
      if (library.uid) await library.load()
      return
    }
    const [ok, result] = await Promise.all([library.load(), loadChoices(panel)])
    if (library.panel !== panel) return
    if (!ok) {
      failed.value = true
      return
    }
    groups.value = result
    initial.value = choices.value.filter((tag) => library.tags.includes(tag))
    selected.value = [...initial.value]
  } catch {
    if (library.panel === panel) failed.value = true
  } finally {
    if (library.panel === panel) loading.value = false
  }
}

watch(() => library.panel, prepare, { immediate: true })

function toggle(tag: string) {
  selected.value = selected.value.includes(tag)
    ? selected.value.filter((item) => item !== tag)
    : [...selected.value, tag]
}

async function save() {
  const panel = library.panel
  const changes = changed.value
  const ok = await library.save(
    changes.filter((tag) => selected.value.includes(tag)),
    changes.filter((tag) => !selected.value.includes(tag)),
  )
  if (panel !== library.panel) return
  if (ok) {
    close()
    message.success(t('tagPicker.saved'))
  } else {
    if (!library.loaded) {
      failed.value = true
      message.warning(t('tagPicker.failed'))
      return
    }
    const missed = changes.filter((tag) => selected.value.includes(tag) !== library.tags.includes(tag))
    initial.value = choices.value.filter((tag) => library.tags.includes(tag))
    selected.value = choices.value.filter((tag) =>
      missed.includes(tag) ? selected.value.includes(tag) : initial.value.includes(tag),
    )
    message.warning(t('tagPicker.partial', { count: missed.length }))
  }
}

const quickOptions = computed(() => [
  {
    key: 'toggle',
    label: library.tags.includes(quick.value?.tag ?? '') ? t('tagPicker.remove') : t('tagPicker.title'),
    disabled: loading.value || library.saving,
  },
  { key: 'copy', label: t('tagPicker.copy') },
])

async function selectQuick(key: string) {
  const tag = quick.value?.tag
  close()
  if (!tag) return
  if (key === 'copy') {
    try {
      await navigator.clipboard.writeText(tag)
      message.success(t('common.copied'))
    } catch {
      message.warning(t('common.copyFailed'))
    }
    return
  }
  if (!library.uid) return message.warning(t('favoriteButton.needLogin'))
  if (!library.loaded) return message.warning(t('tagPicker.loadFailed'))
  const remove = library.tags.includes(tag)
  if (await library.save(remove ? [] : [tag], remove ? [tag] : [])) message.success(t('tagPicker.saved'))
  else message.warning(t('tagPicker.failed'))
}

function onStorage(event: StorageEvent) {
  if (event.key === 'favoriteTags:changed' && library.uid && library.loaded) void library.load(true)
}
onMounted(() => window.addEventListener('storage', onStorage))
onBeforeUnmount(() => window.removeEventListener('storage', onStorage))
</script>

<template>
  <n-dropdown
    v-if="quick"
    trigger="manual"
    show
    :x="quick.x"
    :y="quick.y"
    :options="quickOptions"
    :on-clickoutside="close"
    @select="selectQuick" />
  <n-modal
    :show="library.panel?.kind === 'picker'"
    :mask-closable="!library.saving"
    :close-on-esc="!library.saving"
    @update:show="
      (value) => {
        if (!value) close()
      }
    ">
    <section class="tag-picker" :class="{ sheet: props.mobile }" :aria-label="t('tagPicker.title')">
      <header>
        {{ t('tagPicker.title') }}
        <button class="close" type="button" :aria-label="t('desktop.close')" :disabled="library.saving" @click="close">
          <PhX :size="18" />
        </button>
      </header>
      <div v-if="loading" class="hint"><n-spin size="small" /></div>
      <div v-else-if="failed" class="hint">
        {{ t('tagPicker.loadFailed') }}
        <n-button text @click="prepare">{{ t('common.retry') }}</n-button>
      </div>
      <div v-else-if="!choices.length" class="hint">{{ t('tagPicker.empty') }}</div>
      <template v-else>
        <div class="choices">
          <template v-for="group in groups" :key="group.label">
            <strong v-if="groups.length > 1 || group.label === 'tagPicker.authors'">{{ t(group.label) }}</strong>
            <button
              v-for="tag in group.items"
              :key="tag"
              type="button"
              :aria-pressed="selected.includes(tag)"
              :disabled="library.saving"
              @click="toggle(tag)">
              <PhCheck v-if="selected.includes(tag)" :size="14" />
              {{ tag }}
            </button>
          </template>
        </div>
        <footer>
          <span>{{ t('tagPicker.count', { count: selected.length }) }}</span>
          <n-button type="primary" :disabled="!changed.length" :loading="library.saving" @click="save">
            {{ t('tagPicker.save') }}
          </n-button>
        </footer>
      </template>
    </section>
  </n-modal>
</template>

<style scoped>
.tag-picker {
  display: flex;
  flex-direction: column;
  background: #fff;
  color: #292a2d;
  width: min(420px, 94vw);
  max-height: 74vh;
  border-radius: 16px;
  overflow: hidden;
}
.tag-picker.sheet {
  width: 100%;
  margin: auto 0 0;
  border-radius: 18px 18px 0 0;
  padding-bottom: env(safe-area-inset-bottom);
}
header,
footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 13px 18px;
}
header {
  font-size: 16px;
  font-weight: 600;
}
footer {
  border-top: 1px solid #eee;
  font-size: 13px;
  color: #777;
}
button {
  cursor: pointer;
  font: inherit;
}
.close {
  border: 0;
  background: none;
  padding: 8px;
  display: flex;
  color: #666;
}
.choices {
  overflow: auto;
  display: flex;
  flex-wrap: wrap;
  gap: 9px;
  padding: 2px 18px 20px;
}
.choices strong {
  flex-basis: 100%;
  font-size: 13px;
  font-weight: 500;
  color: #777;
}
.choices strong:not(:first-child) {
  margin-top: 6px;
}
.choices button {
  max-width: 100%;
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding: 6px 11px;
  font-size: 13px;
  border: 1px solid #eee;
  border-radius: 9px;
  background: #fafafa;
  color: #555;
  overflow-wrap: anywhere;
}
.choices button[aria-pressed='true'] {
  border-color: #ffd2a8;
  color: #bc5108;
  background: #fff2e6;
}
.hint {
  padding: 24px;
  text-align: center;
  color: #888;
}
</style>
