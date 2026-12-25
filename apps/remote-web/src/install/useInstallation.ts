import { t } from '../i18n'
import { computed, ref, onUnmounted } from 'vue'
import { HttpError, errorText, isCancellation, taskPath, type RemoteApi, type TaskSnapshot } from '../remote-api'
import type { InstallProgressEvent, InstallerOutcome } from '../../../../packages/contracts/generated/protocol'

export type RemoteGame = {
  game_id: string
  appid: number
  name: string
  library?: string
}
type PatchFormat = 'exe' | 'zip' | '7z'
type Installation = {
  submission_id: string
  game: RemoteGame
  format: PatchFormat
} & (
  | { state: 'receiving' }
  | { state: 'started'; task_id: string }
  | { state: 'upload_failed'; error: { code: string; detail?: string | null } }
)
type Task = TaskSnapshot<InstallProgressEvent, InstallerOutcome>
export type InstallationStatus = {
  label: string
  detail?: string
  tone?: 'info' | 'success' | 'warning' | 'error'
  progress?: number
  progressText?: string
  action?:
    | 'cancel-upload'
    | 'cancel-install'
    | 'recheck-receipt'
    | 'recheck-task'
    | 'review-file'
    | 'return'
  allowRetry?: boolean
}
type InstallationActivity = {
  game: RemoteGame
  stage: 'uploading' | 'installing' | 'recheck' | 'finished'
  status: InstallationStatus
}
const stages: Partial<Record<string, string>> = {
  connecting: 'app.connecting',
  downloading: 'install.reading',
  validating: 'install.validating',
  reading_archive: 'install.readingArchive',
  extracting: 'install.extracting',
  planning: 'install.planning',
  applying: 'install.applying',
  rolling_back: 'install.rollingBack',
  cleanup: 'install.cleanup',
}

export function bytes(value: number) {
  if (value < 1024) return `${value} B`
  const units = ['KiB', 'MiB', 'GiB', 'TiB']
  let size = value / 1024
  let unit = 0
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024
    unit++
  }
  return `${size.toFixed(1)} ${units[unit]}`
}
function uuid() {
  const data = crypto.getRandomValues(new Uint8Array(16))
  data[6] = (data[6] & 15) | 64
  data[8] = (data[8] & 63) | 128
  const h = Array.from(data, (n) => n.toString(16).padStart(2, '0')).join('')
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`
}
export function useInstallation(api: RemoteApi, onCompleted: () => void) {
  const games = ref<RemoteGame[]>([]),
    posters = ref<Record<number, string>>({}),
    selected = ref<RemoteGame>(),
    file = ref<File>()
  const loading = ref(false),
    gamesError = ref(''),
    busy = ref(false),
    status = ref<InstallationStatus>(),
    submittedFormat = ref<PatchFormat>()
  const tracking = ref(false)
  const taskGame = ref<RemoteGame>()
  const taskFile = ref<File>()
  const activity = computed<InstallationActivity | undefined>(() => {
    const game = taskGame.value
    const current = status.value
    if (!game || !current) return
    const stage = !busy.value
      ? 'finished'
      : current.action === 'cancel-upload'
        ? 'uploading'
        : !tracking.value || current.action === 'recheck-task' || current.action === 'recheck-receipt'
          ? 'recheck'
          : 'installing'
    return { game, stage, status: current }
  })
  let request = 0,
    generation = 0,
    pollRequest = 0,
    reconcileRequest = 0,
    timer: number | undefined,
    submission: string | undefined,
    taskId: string | undefined
  let upload: ReturnType<RemoteApi['uploadPatch']> | undefined
  const loaded = new Set<number>(),
    pending = new Set<number>()
  const schedule = (fn: () => void) => {
    window.clearTimeout(timer)
    timer = window.setTimeout(fn, 1000)
  }
  async function refreshGames() {
    const current = ++request
    loading.value = true
    gamesError.value = ''
    try {
      const result = await api.request<{ games: RemoteGame[] }>('/games')
      if (current !== request) return
      games.value = result.games
      posters.value = {}
      loaded.clear()
      pending.clear()
      if (selected.value)
        selected.value =
          games.value.find((g) => g.game_id === selected.value?.game_id) ||
          (selected.value.game_id === taskGame.value?.game_id ? taskGame.value : undefined)
    } catch (error) {
      if (current === request) gamesError.value = errorText(error)
    } finally {
      if (current === request) loading.value = false
    }
  }
  function clearActivity() {
    generation++
    window.clearTimeout(timer)
    submission = undefined
    taskId = undefined
    submittedFormat.value = undefined
    status.value = undefined
    taskGame.value = undefined
    taskFile.value = undefined
    tracking.value = false
  }
  function reviewFile() {
    file.value = taskFile.value
    clearActivity()
  }
  function selectGame(game: RemoteGame) {
    if (selected.value?.game_id !== game.game_id) file.value = undefined
    selected.value = game
  }
  async function loadPosters(ids: readonly number[]) {
    const batch = [...new Set(ids)].filter((id) => !loaded.has(id) && !pending.has(id))
    if (!batch.length) return
    const current = request
    batch.forEach((id) => pending.add(id))
    try {
      const data = await api.request<{
        posters: Record<number, { mime: string; base64: string }>
      }>(`/games/artwork?appids=${batch.join(',')}`)
      if (current !== request) return
      for (const id of batch) {
        const poster = data.posters[id]
        if (poster && ['image/jpeg', 'image/png', 'image/webp'].includes(poster.mime))
          posters.value[id] = `data:${poster.mime};base64,${poster.base64}`
        loaded.add(id)
      }
    } catch {
      /* Missing artwork leaves the game selectable. */
    } finally {
      if (current === request) batch.forEach((id) => pending.delete(id))
    }
  }
  function apply(task: Task) {
    if (task.running) {
      tracking.value = true
      const p = task.progress
      const failure = task.control_error
      const cancelling = task.cancel_requested && !failure
      const label = stages[p?.stage || ''] ?? 'install.installing'
      const progress = p?.total_bytes
        ? p.bytes_done / p.total_bytes
        : p?.total_files
          ? p.files_done / p.total_files
          : undefined
      status.value = {
        get label() { return failure ? t('shared.cancelFailed') : cancelling ? t('install.cancelling') : t(label) },
        tone: failure ? 'warning' : 'info',
        get detail() { return failure ? failure.detail || failure.code : cancelling ? t('install.cancellingDetail') : p?.stage === 'applying' ? t('install.applyingDetail') : undefined },
        get progressText() { return [
          p?.total_bytes != null && `${bytes(p.bytes_done)} / ${bytes(p.total_bytes)}`,
          p?.total_files != null && t('install.fileCount', { done: p.files_done, total: p.total_files }),
        ].filter(Boolean).join(' · ') },
        progress: progress === undefined ? undefined : Math.min(100, progress * 100),
        action: cancelling ? undefined : 'cancel-install',
      }
      schedule(() => void poll())
      return
    }
    const wasTracking = tracking.value
    tracking.value = false
    busy.value = false
    const result = task.result
    const cancelled = result
      ? result.disposition === 'cancelled'
      : task.error && isCancellation(task.error)
    const completed = result?.disposition === 'completed'
    status.value = {
      get label() { return completed ? t('install.completed') : cancelled ? t('install.cancelled') : t('install.failed') },
      tone: completed ? 'success' : cancelled ? 'warning' : 'error',
      get detail() { return completed
        ? t('install.completedDetail')
        : [
            cancelled ? t('install.stopped') : '',
            result?.error || task.error?.detail || task.error?.code,
            result?.state === 'rolled_back'
              ? t('install.rolledBack')
              : t('install.filesMayRemain'),
          ]
            .filter((message): message is string => !!message)
            .join(' ') },
      action: 'return',
    }
    if (completed && wasTracking) onCompleted()
  }
  async function poll(cancelTask = false) {
    const id = taskId
    const current = generation
    const sequence = ++pollRequest
    if (!id) return
    const path = taskPath(id)
    const isCurrent = () => id === taskId && current === generation && (cancelTask || sequence === pollRequest)
    try {
      const task = cancelTask
        ? await api.request<Task>(`${path}/cancel`, 'POST')
        : await api.request<Task>(path)
      if (isCurrent()) apply(task)
    } catch (error) {
      if (!isCurrent()) return
      status.value = {
        get label() { return cancelTask ? t('shared.cancelFailed') : t('install.taskReadFailed') },
        get detail() { return cancelTask ? errorText(error) : t('install.taskReadHelp', { error: errorText(error) }) },
        tone: 'warning',
        action: 'recheck-task',
      }
      if (cancelTask) schedule(() => void poll())
    }
  }
  async function reconcile(expected?: string) {
    const current = generation,
      sequence = ++reconcileRequest
    try {
      const { installation } = await api.request<{
        installation: Installation | null
      }>('/games/installations/current')
      if (current !== generation || sequence !== reconcileRequest || (expected && submission !== expected))
        return
      if (!installation || (expected && installation.submission_id !== expected)) {
        if (expected) {
          busy.value = false
          status.value = {
            get label() { return t('install.missingReceipt') },
            get detail() { return t('install.missingReceiptHelp') },
            tone: 'warning',
            action: 'recheck-receipt',
            allowRetry: !!file.value,
          }
        }
        return
      }
      submission = installation.submission_id
      taskGame.value = installation.game
      submittedFormat.value = installation.format
      if (installation.state === 'started') {
        // The first poll may return a historical result.
        taskId = installation.task_id
        busy.value = true
        status.value = { get label() { return t('install.readingTask') } }
        void poll()
        return
      }
      if (installation.state === 'upload_failed') {
        tracking.value = false
        busy.value = false
        status.value = {
          get label() { return t('install.uploadIncomplete') },
          detail: installation.error.detail || installation.error.code,
          tone: 'error',
          action: 'review-file',
        }
        return
      }
      tracking.value = true
      busy.value = true
      status.value = {
        get label() { return t('install.recoveringUpload') },
        get detail() { return t('install.checkingUpload') },
        action: 'recheck-receipt',
      }
      schedule(() => void reconcile(installation.submission_id))
    } catch (error) {
      if (current === generation && sequence === reconcileRequest)
        status.value = {
          get label() { return t('install.unknownUpload') },
          get detail() { return errorText(error) },
          tone: 'warning',
          action: 'recheck-receipt',
        }
    }
  }
  function submit() {
    const game = selected.value,
      chosen = file.value,
      format = chosen?.name.match(/\.(exe|zip|7z)$/i)?.[1].toLowerCase() as PatchFormat | undefined
    if (!game || !chosen || !format || busy.value) return
    window.clearTimeout(timer)
    const current = ++generation,
      id = uuid()
    submission = id
    taskId = undefined
    taskGame.value = game
    taskFile.value = chosen
    submittedFormat.value = format
    tracking.value = true
    busy.value = true
    status.value = {
      get label() { return t('install.uploading') },
      get detail() { return t('install.autoInstall') },
      progressText: `0 B / ${bytes(chosen.size)}`,
      progress: 0,
      action: 'cancel-upload',
    }
    upload = api.uploadPatch(
      { gameId: game.game_id, format, file: chosen, submissionId: id },
      {
        onProgress(p) {
          if (current !== generation) return
          const sent = p.total !== null && p.sent === p.total
          status.value = {
            get label() { return sent ? t('install.awaitingHost') : t('install.uploading') },
            get detail() { return sent ? t('install.awaitingReceipt') : t('install.autoInstall') },
            progressText: `${bytes(p.sent)} / ${bytes(p.total ?? chosen.size)}`,
            progress: sent ? 100 : p.total ? (p.sent / p.total) * 100 : undefined,
            action: 'cancel-upload',
          }
        },
      },
    )
    void upload.result
      .then((result) => {
        if (current !== generation) return
        upload = undefined
        taskId = result.task_id
        status.value = { get label() { return t('install.installing') }, action: 'cancel-install' }
        void poll()
      })
      .catch((error) => {
        if (current !== generation) return
        upload = undefined
        if (error instanceof HttpError) {
          tracking.value = false
          busy.value = false
          const installerBusy = error.code === 'installer_busy'
          status.value = {
            get label() { return installerBusy ? t('install.hostBusy') : t('install.uploadIncomplete') },
            get detail() { return installerBusy ? t('install.hostBusyHelp') : errorText(error) },
            tone: installerBusy ? 'warning' : 'error',
            action: 'review-file',
          }
          return
        }
        status.value = {
          get label() { return errorText(error) },
          get detail() { return t('install.uploadUnconfirmed') },
          tone: 'warning',
          action: 'recheck-receipt',
        }
        void reconcile(id)
      })
  }
  function cancel() {
    if (upload) {
      upload.cancel()
      return
    }
    if (!taskId) return
    window.clearTimeout(timer)
    generation++
    status.value = { get label() { return t('install.cancelling') }, get detail() { return t('install.cancellingDetail') } }
    return poll(true)
  }
  function recheck() {
    if (taskId) void poll()
    else void reconcile(submission)
  }
  onUnmounted(() => {
    generation++
    request++
    window.clearTimeout(timer)
    upload?.cancel()
  })
  return {
    games,
    posters,
    selected,
    file,
    loading,
    gamesError,
    busy,
    activity,
    taskFile,
    submittedFormat,
    refreshGames,
    selectGame,
    loadPosters,
    restoreCurrent: () => reconcile(),
    submit,
    reviewFile,
    clearActivity,
    cancel,
    recheck,
  }
}
