import { computed, ref, onUnmounted } from 'vue'
import {
  HttpError,
  errorText,
  type RemoteApi,
  type TaskSnapshot,
} from '../remote-api'
import type {
  InstallProgressEvent,
  InstallerOutcome,
} from '../../../../packages/contracts/generated/protocol'

export type RemoteGame = {
  game_id: string
  appid: number
  name: string
  library?: string
}
type PatchFormat = 'exe' | 'zip'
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
    const batch = [...new Set(ids)].filter(
      (id) => !loaded.has(id) && !pending.has(id),
    )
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
        if (
          poster &&
          ['image/jpeg', 'image/png', 'image/webp'].includes(poster.mime)
        )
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
      const stages: Record<string, string> = {
        connecting: '正在连接',
        downloading: '正在读取',
        validating: '正在校验',
        reading_archive: '正在读取压缩包',
        extracting: '正在解压',
        planning: '正在准备安装',
        applying: '正在写入文件',
        rolling_back: '正在恢复',
        cleanup: '正在清理',
      }
      const p = task.progress
      const cancelling = task.cancel_requested && !task.control_error
      const progress = p?.total_bytes
        ? p.bytes_done / p.total_bytes
        : p?.total_files
          ? p.files_done / p.total_files
          : undefined
      status.value = {
        label: task.control_error
          ? '取消失败'
          : cancelling
            ? '正在取消安装'
            : stages[p?.stage || ''] || '正在安装',
        tone: task.control_error ? 'warning' : 'info',
        detail: task.control_error
          ? task.control_error.detail || task.control_error.code
          : cancelling
            ? '等待宿主完成取消操作。'
            : p?.stage === 'applying' ? '正在应用补丁文件。' : undefined,
        progressText: [
          p?.total_bytes != null
            ? `${bytes(p.bytes_done)} / ${bytes(p.total_bytes)}`
            : '',
          p?.total_files != null
            ? `文件 ${p.files_done} / ${p.total_files}`
            : '',
        ]
          .filter(Boolean)
          .join(' · '),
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
    const cancelled =
      result?.disposition === 'cancelled' ||
      (!result &&
        !!task.error &&
        ['cancelled', 'task_cancelled', 'user_cancelled'].includes(
          task.error.code,
        ))
    const completed = result?.disposition === 'completed'
    status.value = {
      label: completed ? '安装完成' : cancelled ? '安装已取消' : '安装失败',
      tone: completed ? 'success' : cancelled ? 'warning' : 'error',
      detail: completed
        ? '补丁已写入宿主游戏目录。'
        : [
            cancelled ? '任务已停止。' : '',
            result?.error || task.error?.detail || task.error?.code,
            result?.state === 'rolled_back'
              ? '已写入的文件已回滚。'
              : '若已开始写入，已写入的文件可能保留。',
          ]
            .filter((message): message is string => !!message)
            .map((message) => /[。！？.!?]$/.test(message) ? message : `${message}。`)
            .join(''),
      action: 'return',
    }
    if (completed && wasTracking) onCompleted()
  }
  async function poll() {
    const id = taskId,
      current = generation,
      sequence = ++pollRequest
    if (!id) return
    try {
      const task = await api.request<Task>(`/tasks/${encodeURIComponent(id)}`)
      if (id === taskId && current === generation && sequence === pollRequest)
        apply(task)
    } catch (error) {
      if (id === taskId && current === generation && sequence === pollRequest)
        status.value = {
          label: '无法读取安装状态',
          detail: `宿主可能仍在安装，请重查状态。 ${errorText(error)}`,
          tone: 'warning',
          action: 'recheck-task',
        }
    }
  }
  async function reconcile(expected?: string) {
    const current = generation,
      sequence = ++reconcileRequest
    try {
      const { installation } = await api.request<{
        installation: Installation | null
      }>('/games/installations/current')
      if (
        current !== generation ||
        sequence !== reconcileRequest ||
        (expected && submission !== expected)
      )
        return
      if (
        !installation ||
        (expected && installation.submission_id !== expected)
      ) {
        if (expected) {
          busy.value = false
          status.value = {
            label: '未找到本次上传回执',
            detail: '请确认宿主状态后再手动重新提交。',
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
        status.value = { label: '正在读取安装状态' }
        void poll()
        return
      }
      if (installation.state === 'upload_failed') {
        tracking.value = false
        busy.value = false
        status.value = {
          label: '上传未完成',
          detail: installation.error.detail || installation.error.code,
          tone: 'error',
          action: 'review-file',
        }
        return
      }
      tracking.value = true
      busy.value = true
      status.value = {
        label: '正在恢复上传状态',
        detail: '正在确认宿主是否接收成功。',
        action: 'recheck-receipt',
      }
      schedule(() => void reconcile(installation.submission_id))
    } catch (error) {
      if (current === generation && sequence === reconcileRequest)
        status.value = {
          label: '无法确认上传状态',
          detail: errorText(error),
          tone: 'warning',
          action: 'recheck-receipt',
        }
    }
  }
  function submit() {
    const game = selected.value,
      chosen = file.value,
      format = chosen?.name.match(/\.(exe|zip)$/i)?.[1].toLowerCase() as PatchFormat | undefined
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
      label: '正在上传',
      detail: '上传完成后自动安装。',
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
            label: sent ? '等待宿主确认' : '正在上传',
            detail: sent ? '补丁文件传输完毕，正在等待安装回执。' : '上传完成后自动安装。',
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
        status.value = { label: '正在安装', action: 'cancel-install' }
        void poll()
      })
      .catch((error) => {
        if (current !== generation) return
        upload = undefined
        if (error instanceof HttpError) {
          tracking.value = false
          busy.value = false
          status.value = error.code === 'installer_busy'
            ? {
                label: '宿主正在处理其他补丁',
                detail: '等宿主的当前任务结束，再重新提交文件。',
                tone: 'warning',
                action: 'review-file',
              }
            : {
                label: '上传未完成',
                detail: errorText(error),
                tone: 'error',
                action: 'review-file',
              }
          return
        }
        status.value = {
          label: errorText(error),
          detail: '还没有确认宿主是否接收成功。',
          tone: 'warning',
          action: 'recheck-receipt',
        }
        void reconcile(id)
      })
  }
  async function cancel() {
    if (upload) {
      upload.cancel()
      return
    }
    const id = taskId
    if (!id) return
    window.clearTimeout(timer)
    const current = ++generation
    ++pollRequest
    status.value = {
      label: '正在取消安装',
      detail: '等待宿主完成取消操作。',
    }
    try {
      const task = await api.request<Task>(
        `/tasks/${encodeURIComponent(id)}/cancel`,
        'POST',
      )
      if (id === taskId && current === generation) apply(task)
    } catch (error) {
      if (id === taskId && current === generation) {
        status.value = {
          label: '取消失败',
          detail: errorText(error),
          tone: 'warning',
          action: 'recheck-task',
        }
        schedule(() => void poll())
      }
    }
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
