import type { DownloadTaskState } from './bindings.ts'
import type { ProgressData } from './types.ts'
import { t } from './i18n.ts'

const labels: Record<DownloadTaskState, string> = {
  Pending: 'progresses.queuedShort',
  Downloading: 'progresses.downloading',
  Paused: 'progresses.paused',
  Completed: 'progresses.completed',
  Failed: 'progresses.failed',
}

type Counts = Pick<ProgressData, 'state' | 'downloadedImgCount' | 'totalImgCount'>

export function downloadProgress({ state, downloadedImgCount: done, totalImgCount: total }: Counts) {
  const label = t(labels[state])
  return {
    percentage: total > 0 ? Math.min(100, (done / total) * 100) : state === 'Completed' ? 100 : 0,
    indicator: total > 0 ? `${label} ${done}/${total}` : label,
  }
}

export function updateDownload(progress: ProgressData, data: Counts) {
  const { state, downloadedImgCount, totalImgCount } = data
  Object.assign(progress, { state, downloadedImgCount, totalImgCount }, downloadProgress(data))
}
