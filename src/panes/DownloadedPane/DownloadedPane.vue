<script setup lang="tsx">
import { enqueuePdf } from '../../pdfTasks.ts'
import ComicBatchBar from '../../components/ComicBatchBar.vue'
import { showError } from '../../errors.ts'
import { Comic, commands } from '../../bindings.ts'
import { computed, nextTick, ref, watch, watchEffect, reactive, onBeforeUnmount } from 'vue'
import DownloadedComicCard from './components/DownloadedComicCard.vue'
import { PhFolderOpen, PhMagnifyingGlass } from '@phosphor-icons/vue'
import { useStore } from '../../store.ts'
import LoadingSpinner from '../../components/LoadingSpinner.vue'
import { useMessage, useDialog, NButton, NIcon, NInput, NPagination, NPopover, NTag } from 'naive-ui'
import { PhTag } from '@phosphor-icons/vue'
import { useI18n } from '../../i18n.ts'
import { useLocalTags } from '../../localTags.ts'
import { tagExpandLabel } from '../../tagCloudPaging.ts'
import { openReaderForComic } from '../../reader/localReader.ts'

const store = useStore()
const { t } = useI18n()

const loading = ref(false)
const listRef = ref<HTMLElement>()

/// 批量操作只作用于当前页的勾选项。
const checkedIds = ref<Set<number>>(new Set())
const message = useMessage()
const dialog = useDialog()
const picking = ref(false)
const viewState = () => ({ query: '', filters: [] as string[], page: 1, scroll: 0 })
const views = reactive({ DownloadDir: viewState(), ExportDir: viewState() })
const view = computed(() => views[store.localLibrarySource])
const selectedFilters = computed({
  get: () => view.value.filters,
  set: (v: string[]) => {
    view.value.filters = v
  },
})
const tagsExpanded = ref<boolean>(false)
const { tags: tagStats, tagPaging, loadLocalTags: reloadTags } = useLocalTags()

const {
  visible: visibleTags,
  remaining: remainingTags,
  hasMore: hasMoreTags,
  canCollapse: canCollapseTags,
  loadMore: loadMoreTags,
  collapse: collapseTags,
} = tagPaging

const tagCloudCount = computed(() => tagStats.value.length)

function toggleFilter(key: string) {
  selectedFilters.value = selectedFilters.value.includes(key)
    ? selectedFilters.value.filter((item) => item !== key)
    : [...selectedFilters.value, key]
}

watch(tagStats, (tags) => {
  if (selectedFilters.value.length === 0) {
    return
  }
  const available = new Set(tags.map((tag) => tag.name))
  const kept = selectedFilters.value.filter((name) => available.has(name))
  if (kept.length !== selectedFilters.value.length) {
    selectedFilters.value = kept
  }
})

const query = computed({
  get: () => view.value.query,
  set: (v: string) => {
    view.value.query = v
  },
})
watch([query, selectedFilters, () => store.localLibrarySource], ([, , source], [, , old]) => {
  if (source !== old) return
  currentPage.value = 1
  clearChecked()
  view.value.scroll = 0
  listRef.value?.scrollTo({ top: 0 })
})
const PAGE_SIZE = 40
// 当前页码
const currentPage = computed({
  get: () => view.value.page,
  set: (v: number) => {
    view.value.page = v
  },
})
// 总页数
const pageCount = computed<number>(() => {
  if (filteredComics.value.length === 0) {
    return 1
  }
  return Math.ceil(filteredComics.value.length / PAGE_SIZE)
})
// 筛选后的漫画（没选就是全部），多个筛选项之间是「且」
const filteredComics = computed<Comic[]>(() => {
  const key = query.value.trim().toLowerCase()
  return store.downloadedComics.filter(
    (comic) =>
      (!key ||
        [comic.name, String(comic.id), ...(comic.author ?? [])].some((part) => part.toLowerCase().includes(key))) &&
      selectedFilters.value.every((name) => comic.tags?.includes(name)),
  )
})
// 当前页的漫画
const currentPageComics = computed<Comic[]>(() => {
  const start = (currentPage.value - 1) * PAGE_SIZE
  const end = start + PAGE_SIZE
  return filteredComics.value.slice(start, end)
})
// 确保当前页码不超过总页数
watchEffect(() => {
  if (!loading.value && currentPage.value > pageCount.value) {
    currentPage.value = pageCount.value
  }
})

watch([currentPage, () => store.localLibrarySource], ([, source], [, old]) => {
  if (source !== old) return
  clearChecked()
  listRef.value?.scrollTo({ top: 0, behavior: 'instant' })
})

// 当前库存来源：下载目录 / 导出目录（视图偏好，存在 localStorage 里）
const fromExportDir = computed(() => store.localLibrarySource === 'ExportDir')
// 单选组用它：改了就直接落到 localStorage，不经过 config
const localLibrarySource = computed({
  get: () => store.localLibrarySource,
  set: (value: 'DownloadDir' | 'ExportDir') => {
    if (value === store.localLibrarySource) return
    if (!loading.value) view.value.scroll = listRef.value?.scrollTop ?? 0
    loading.value = true
    store.setLocalLibrarySource(value)
  },
})

// 阅读器：和详情页共用同一个入口（本地库存直接读，导出过的 cbz 也走同一套判断）
async function openReader(comic: Comic) {
  await openReaderForComic(comic)
}

// 连点切换来源时会有多个请求在飞，只认最后一次的结果
let reloadSeq = 0

/// 扫盘期间盖住列表：全库扫描可能要几秒，不给反馈会以为是空的

const scanFailed = ref(false)
function clearFilters() {
  selectedFilters.value = []
  query.value = ''
}

/// resetPage：换来源/切页签要回第一页；只是删掉一本时保持当前页码，免得跳回开头
async function reloadComics(resetPage: boolean = true, force = false) {
  const seq = ++reloadSeq
  const source = store.localLibrarySource
  loading.value = true
  scanFailed.value = false
  const top = views[source].scroll
  clearChecked()
  try {
    const comics = await commands.getLocalComics(source, force)
    if (seq !== reloadSeq || source !== store.localLibrarySource) return
    store.downloadedComics = comics
    if (resetPage) {
      currentPage.value = 1
      listRef.value?.scrollTo({ top: 0 })
    }
    void reloadTags()
  } catch (error) {
    if (seq !== reloadSeq) return
    console.error(error)
    scanFailed.value = true
  } finally {
    if (seq === reloadSeq) {
      loading.value = false
      await nextTick()
      if (seq === reloadSeq) listRef.value?.scrollTo({ top: resetPage ? 0 : top })
    }
  }
}

/// 卡片里删掉一本之后：重新扫盘（标签云的数量也跟着刷新），页码尽量留在原地
function handleComicDeleted() {
  void reloadComics(false)
}

watch(
  () => store.localFilesRevision,
  () => {
    if (store.currentTabName === 'downloaded') handleComicDeleted()
  },
)

// 监听标签页变化，更新漫画列表
watch(
  () => store.currentTabName,
  async (_, previous) => {
    if (previous === 'chapter' && store.currentTabName === 'downloaded' && !scanFailed.value) return
    if (store.currentTabName !== 'downloaded') {
      return
    }
    await reloadComics(false)
  },
  { immediate: true },
)

// 切换库存来源后重新加载
watch(
  () => store.localLibrarySource,
  async (value, oldValue) => {
    if (value === undefined || value === oldValue || store.currentTabName !== 'downloaded') {
      return
    }
    await reloadComics(false)
  },
)

const currentDir = computed(() => {
  if (store.config === undefined) {
    return ''
  }
  return fromExportDir.value ? store.config.exportDir : store.config.downloadDir
})

async function showCurrentDirInFileManager() {
  const dir = currentDir.value
  if (dir === '') {
    return
  }
  const result = await commands.showPathInFileManager(dir)
  if (result.status === 'error') {
    console.error(result.error)
  }
}

function choose(comic: Comic, multi: boolean) {
  if (!multi) clearChecked()
  picking.value = true
  handleCheckboxClick(comic)
}
function selectPage() {
  picking.value = true
  currentPageComics.value.forEach((c) => checkedIds.value.add(c.id))
}
function clearChecked() {
  picking.value = false
  checkedIds.value.clear()
}

function checkboxChecked(comic: Comic): boolean {
  return checkedIds.value.has(comic.id)
}

function handleCheckboxClick(comic: Comic) {
  if (checkedIds.value.has(comic.id)) {
    checkedIds.value.delete(comic.id)
    if (!checkedIds.value.size) clearChecked()
  } else {
    checkedIds.value.add(comic.id)
  }
}

const selectedComics = computed(() => currentPageComics.value.filter(comic => checkedIds.value.has(comic.id)))
const deleting = ref(false)
const exporting = ref(false)
const batchDisabled = computed(() => loading.value || exporting.value || deleting.value || !selectedComics.value.length)

function confirmDeleteChecked() {
  if (batchDisabled.value || checking.value) return
  const source = store.localLibrarySource
  const directory = t(fromExportDir.value ? 'settings.export.dir' : 'settings.download.dir')
  const ids = selectedComics.value.map(comic => comic.id)
  const prompt = dialog.warning({
    title: `${t('downloaded.deleteTitle')} · ${directory}`,
    content: t('mobile.deleteConfirmContent', { count: ids.length }),
    positiveText: t('downloaded.delete'),
    positiveButtonProps: { type: 'error' },
    negativeText: t('common.cancel'),
    onPositiveClick: async () => {
      if (batchDisabled.value || source !== store.localLibrarySource ||
          ids.length !== checkedIds.value.size || ids.some(id => !checkedIds.value.has(id))) return
      deleting.value = true
      prompt.loading = true
      prompt.closable = prompt.maskClosable = prompt.closeOnEsc = false
      prompt.negativeButtonProps = { disabled: true }
      const failed = new Set<number>()
      try {
        for (const [index, id] of ids.entries()) {
          prompt.content = `${t('mobile.deleting')} ${index + 1} / ${ids.length}`
          try {
            const result = await commands.deleteLocalComic(id, source)
            if (result.status === 'error') {
              failed.add(id)
              console.error(result.error)
            }
          } catch (error) {
            failed.add(id)
            console.error(error)
          }
        }
        await reloadComics(false, true)
        if (!failed.size) {
          message.success(t('mobile.deleteDone', { count: ids.length }))
          return
        }
        message.warning(t('mobile.deleteFailed', { count: failed.size }))
        if (source === store.localLibrarySource && !scanFailed.value) {
          for (const comic of currentPageComics.value) {
            if (failed.has(comic.id)) checkedIds.value.add(comic.id)
          }
          picking.value = checkedIds.value.size > 0
        }
      } finally {
        deleting.value = false
      }
    },
  })
}

async function exportChecked(format: 'pdf' | 'cbz') {
  if (batchDisabled.value) return
  const comics = selectedComics.value
  if (format === 'pdf') {
    const source = fromExportDir.value ? 'ExportDir' : undefined
    const jobs = comics.map(comic => enqueuePdf(comic, { source }))
    clearChecked()
    message.info(t('exportProgress.pdfQueued'))
    const results = await Promise.all(jobs)
    const failed = results.filter(result => result.status === 'error' && result.error.code !== 'pdf_cancelled').length
    const completed = results.filter(result => result.status === 'ok').length
    if (failed) message.warning(t('mobile.pdfFailed', { count: failed }))
    else if (completed) message.success(t('mobile.pdfExported', { count: completed }))
    return
  }
  exporting.value = true
  message.info(t('mobile.exportStarted'))
  try {
    for (const comic of comics) {
      const result = await commands.exportCbz(comic)
      if (result.status === 'error') {
        showError(result.error)
        return
      }
    }
    message.success(t('desktop.finished'))
  } finally {
    exporting.value = false
  }
}

function exportCbz() {
  void exportChecked('cbz')
}

function exportPdf() {
  void exportChecked('pdf')
}

const checking = ref(false)
const checkedCount = ref(0)
let disposed = false
onBeforeUnmount(() => {
  disposed = true
})
async function checkUpdates() {
  if (checking.value || loading.value) return
  checking.value = true
  checkedCount.value = 0
  const source = store.localLibrarySource
  const exportingSource = source === 'ExportDir'
  const plans: { comic: Comic; ids: number[] }[] = []
  let failures = 0
  try {
    const books = await commands.getLocalComics(source, false)
    for (const book of books) {
      if (disposed || source !== store.localLibrarySource) return
      try {
        const detail = await commands.getComic(book.id)
        if (detail.status === 'error') {
          failures++
          continue
        }
        const existing = new Set(
          book.chapterInfos
            .filter((c) => (exportingSource ? c.isCbzExported || c.isPdfExported : c.isDownloaded))
            .map((c) => c.chapterId),
        )
        const ids = detail.data.chapterInfos
          .filter(
            (c) =>
              !existing.has(c.chapterId) &&
              (exportingSource
                ? !c.isCbzExported && !c.isPdfExported
                : !c.isDownloaded &&
                  !['Downloading', 'Pending', 'Paused'].includes(store.progresses.get(c.chapterId)?.state ?? '')),
          )
          .map((c) => c.chapterId)
        if (ids.length) plans.push({ comic: detail.data, ids })
      } catch {
        failures++
      } finally {
        checkedCount.value++
      }
    }
    if (disposed || source !== store.localLibrarySource) return
    if (failures) message.warning(t('desktop.errors', { count: failures }))
    const count = plans.reduce((n, p) => n + p.ids.length, 0)
    if (!count) {
      if (!failures) message.info(t('desktop.current'))
      return
    }
    const action = t(exportingSource ? 'downloaded.exportCbz' : 'common.download')
    dialog.create({
      title: t('desktop.check'),
      content: t('desktop.updates', { count, action }),
      positiveText: action,
      negativeText: t('common.cancel'),
      onPositiveClick: async () => {
        let failed = 0
        for (const { comic, ids } of plans) {
          try {
            if (exportingSource) {
              const result = await commands.exportCbzChaptersWithoutDownload(comic, ids)
              if (result.status === 'error') failed += ids.length
            } else failed += (await commands.createDownloadTasks(comic, ids)).length
          } catch {
            failed += ids.length
          }
        }
        if (failed) message.warning(t('desktop.queueFailed', { count: failed }))
        else message.success(t(exportingSource ? 'mobile.exportStarted' : 'desktop.queued', { count }))
      },
    })
  } catch (error) {
    message.error(String(error))
  } finally {
    checking.value = false
  }
}
defineExpose({
  back() {
    if (!picking.value) return false
    clearChecked()
    return true
  },
})
</script>

<template>
  <div v-if="store.config !== undefined" class="h-full flex flex-col relative">
    <div class="library-tools">
      <div class="source-switch">
        <button type="button" :aria-pressed="!fromExportDir" @click="localLibrarySource = 'DownloadDir'">
          {{ t('settings.download.dir') }}
        </button>
        <button type="button" :aria-pressed="fromExportDir" @click="localLibrarySource = 'ExportDir'">
          {{ t('settings.export.dir') }}
        </button>
      </div>
      <div class="source-actions">
        <n-button
          quaternary
          size="small"
          :title="currentDir"
          :aria-label="t('settings.download.openInFileManager')"
          @click="showCurrentDirInFileManager">
          <PhFolderOpen :size="18" />
        </n-button>
        <n-button size="small" :disabled="loading" @click="reloadComics(false, true)">{{ t('common.refresh') }}</n-button>
        <n-button size="small" :loading="checking" :disabled="loading" @click="checkUpdates">
          {{ t('desktop.check') }}{{ checking ? ' ' + checkedCount : '' }}
        </n-button>
      </div>
      <n-input
        v-model:value="query"
        clearable
        size="small"
        class="library-search"
        :placeholder="t('search.keywordLabel')">
        <template #prefix><PhMagnifyingGlass :size="15" /></template>
      </n-input>
      <n-popover v-model:show="tagsExpanded" trigger="click" placement="bottom-end" :width="440" raw>
        <template #trigger>
          <n-button
            class="library-tags"
            size="small"
            :type="selectedFilters.length ? 'primary' : 'default'"
            :disabled="tagCloudCount === 0">
            <template #icon>
              <n-icon>
                <PhTag />
              </n-icon>
            </template>
            {{ t('downloaded.tagCloud', { count: tagCloudCount }) }}
          </n-button>
        </template>
        <div class="flex max-h-[60vh] flex-col gap-2 overflow-auto rounded-md bg-white p-3 shadow-lg">
          <div v-if="tagStats.length > 0" class="flex flex-col gap-1">
            <span class="text-xs text-gray-500">{{ t('downloaded.localTags') }}</span>
            <div class="flex flex-wrap items-center gap-1">
              <n-tag
                v-for="tag in visibleTags"
                :key="tag.name"
                size="small"
                checkable
                :checked="selectedFilters.includes(tag.name)"
                @update:checked="toggleFilter(tag.name)">
                {{ tag.name }} {{ tag.count }}
              </n-tag>
            </div>
          </div>
          <div class="flex items-center gap-2">
            <n-button v-if="hasMoreTags" size="small" quaternary @click="loadMoreTags">
              {{ tagExpandLabel(t, remainingTags) }}
            </n-button>
            <n-button v-if="canCollapseTags" size="small" quaternary @click="collapseTags">
              {{ t('common.collapse') }}
            </n-button>
            <template v-if="selectedFilters.length > 0">
              <span class="text-xs text-gray-500">
                {{ t('downloaded.filteredCount', { count: filteredComics.length }) }}
              </span>
              <n-button size="small" quaternary type="error" @click="selectedFilters = []">
                {{ t('search.resetFilters') }}
              </n-button>
            </template>
          </div>
        </div>
      </n-popover>
    </div>
    <div v-if="selectedFilters.length" class="flex gap-1 px-2 pb-2 items-center flex-wrap">
      <n-tag v-for="key in selectedFilters" :key="key" closable size="small" @close="toggleFilter(key)">
        {{ key }}
      </n-tag>
    </div>
    <ComicBatchBar
      v-if="picking"
      :count="checkedIds.size"
      :disabled="batchDisabled"
      :pdf-only="fromExportDir"
      @clear="clearChecked"
      @page="selectPage"
      @cbz="exportCbz"
      @pdf="exportPdf">
      <n-button size="small" type="error" secondary :disabled="batchDisabled || checking" @click="confirmDeleteChecked">
        {{ t('downloaded.delete') }}
      </n-button>
    </ComicBatchBar>
    <div v-if="loading" class="flex flex-col items-center gap-3 py-16 text-orange">
      <loading-spinner :size="14" />
      <span class="text-sm text-gray-500">{{ t('downloaded.scanning') }}</span>
    </div>

    <div v-else-if="scanFailed" class="flex flex-col gap-3 items-center py-12 text-sm text-gray-500">
      {{ t('desktop.scanFailed') }}
      <n-button size="small" @click="reloadComics(true, true)">{{ t('common.retry') }}</n-button>
    </div>
    <div v-else-if="!filteredComics.length" class="flex flex-col gap-3 items-center py-12 text-sm text-gray-500">
      {{ store.downloadedComics.length ? t('desktop.noMatches') : t('downloaded.empty') }}
      <n-button v-if="query || selectedFilters.length" size="small" @click="clearFilters">
        {{ t('search.resetFilters') }}
      </n-button>
      <n-button v-else size="small" @click="reloadComics(true, true)">{{ t('common.refresh') }}</n-button>
    </div>
    <div
      ref="listRef"
      v-show="!loading && !scanFailed && filteredComics.length"
      class="comic-grid overflow-auto box-border px-2 downloaded-pane-list mb-2"
      @click="clearChecked"
      @scroll="!loading && (view.scroll=($event.target as HTMLElement).scrollTop)">
      <DownloadedComicCard
        v-for="comic in currentPageComics"
        :key="comic.id"
        :data-key="comic.id"
        :class="[checkedIds.has(comic.id) ? 'selected shadow-md' : 'hover:bg-gray-1']"
        :comic="comic"
        :from-export-dir="fromExportDir"
        :checkbox-checked="checkboxChecked"
        :picking="picking"
        @select="choose(comic, $event)"
        @page="selectPage"
        @read="openReader"
        @deleted="handleComicDeleted" />
    </div>

    <div
      v-if="!loading && !scanFailed && filteredComics.length"
      class="flex items-center justify-center gap-3 box-border p-2 pt-0 mt-auto">
      <span class="text-xs text-gray-500">
        {{ t('downloaded.totalCount', { count: filteredComics.length }) }}
      </span>
      <n-pagination :page-count="pageCount" :page="currentPage" @update:page="currentPage = $event" />
    </div>
  </div>
</template>

<style scoped>
.relative {
  container-type: inline-size;
}
.downloaded-pane-list {
  padding-bottom: var(--batch-space, 0px);
}
.library-tools {
  display: grid;
  align-items: center;
  padding: 8px 8px 12px;
  grid-template-columns: auto minmax(0, 1fr) auto auto;
  grid-template-areas: 'source search tags actions';
  gap: 10px;
}
.source-switch {
  grid-area: source;
  background: #f3f3f4;
  border-radius: 9px;
  display: flex;
  padding: 3px;
}
.source-switch button {
  font: inherit;
  font-size: 13px;
  border: 0;
  border-radius: 7px;
  color: #65666b;
  background: none;
  padding: 0 14px;
  height: 27px;
  cursor: pointer;
}
.source-switch button[aria-pressed='true'] {
  background: white;
  box-shadow: 0 1px 4px #2221;
  color: #c5540b;
  font-weight: 600;
}
.source-actions {
  grid-area: actions;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 4px;
}
.library-search {
  grid-area: search;
  min-width: 0;
}
.library-tags {
  grid-area: tags;
}
@container (max-width: 805px) {
  .library-tools {
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-areas: 'source actions' 'search tags';
    gap: 9px;
  }
  .source-switch {
    justify-self: start;
  }
}

.downloaded-pane-list {
  @apply select-none overflow-auto;
}
</style>
