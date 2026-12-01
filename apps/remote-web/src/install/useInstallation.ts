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
type Installation = {
  submission_id: string
  game: RemoteGame
  format: 'exe' | 'zip'
} & (
  | { state: 'receiving' }
  | { state: 'started'; task_id: string }
  | { state: 'upload_failed'; error: { code: string; detail?: string | null } }
)
type Task = TaskSnapshot<InstallProgressEvent, InstallerOutcome>
type Status = {
  label: string
  detail?: string
  progress?: number
  action?: 'cancel' | 'recheck'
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
    status = ref<Status>()
  const tracking = ref(false)
  const taskInProgress = computed(() => busy.value && tracking.value)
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
          (status.value ? selected.value : undefined)
    } catch (error) {
      if (current === request) gamesError.value = errorText(error)
    } finally {
      if (current === request) loading.value = false
    }
  }
  function selectGame(game: RemoteGame) {
    if (selected.value?.game_id !== game.game_id) {
      generation++
      window.clearTimeout(timer)
      submission = undefined
      taskId = undefined
      status.value = undefined
      file.value = undefined
      tracking.value = false
    }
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
      status.value = {
        label: task.control_error
          ? '取消失败'
          : cancelling
            ? '正在取消'
            : stages[p?.stage || ''] || '正在安装',
        detail: [
          p?.total_bytes != null
            ? `${bytes(p.bytes_done)} / ${bytes(p.total_bytes)}`
            : '',
          p?.total_files != null
            ? `文件 ${p.files_done} / ${p.total_files}`
            : '',
          task.control_error?.detail || task.control_error?.code,
        ]
          .filter(Boolean)
          .join(' · '),
        progress: p?.total_bytes
          ? Math.min(100, (p.bytes_done / p.total_bytes) * 100)
          : undefined,
        action: cancelling ? undefined : 'cancel',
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
      detail: completed
        ? ''
        : [
            result?.error || task.error?.detail || task.error?.code,
            result?.state === 'rolled_back' ? '' : '若已写入文件，文件未恢复',
          ]
            .filter(Boolean)
            .join('。 '),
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
          label: '任务状态读取失败',
          detail: errorText(error),
          action: 'recheck',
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
            action: 'recheck',
          }
        }
        return
      }
      submission = installation.submission_id
      selected.value = installation.game
      if (installation.state === 'started') {
        // The first poll may return a historical result.
        taskId = installation.task_id
        busy.value = true
        void poll()
        return
      }
      if (installation.state === 'upload_failed') {
        tracking.value = false
        busy.value = false
        status.value = {
          label: '上传未完成',
          detail: installation.error.detail || installation.error.code,
        }
        return
      }
      tracking.value = true
      busy.value = true
      status.value = { label: '正在恢复上传状态' }
      schedule(() => void reconcile(installation.submission_id))
    } catch (error) {
      if (current === generation && sequence === reconcileRequest)
        status.value = {
          label: '无法确认上传状态',
          detail: errorText(error),
          action: 'recheck',
        }
    }
  }
  function submit() {
    const game = selected.value,
      chosen = file.value,
      format = chosen?.name.match(/\.(exe|zip)$/i)?.[1].toLowerCase() as
        | 'exe'
        | 'zip'
        | undefined
    if (!game || !chosen || !format || busy.value) return
    window.clearTimeout(timer)
    const current = ++generation,
      id = uuid()
    submission = id
    taskId = undefined
    tracking.value = true
    busy.value = true
    status.value = {
      label: '正在上传',
      detail: `0 B / ${bytes(chosen.size)}`,
      progress: 0,
      action: 'cancel',
    }
    upload = api.uploadPatch(
      { gameId: game.game_id, format, file: chosen, submissionId: id },
      {
        onProgress(p) {
          if (current === generation)
            status.value = {
              label: '正在上传',
              detail: `${bytes(p.sent)} / ${bytes(p.total ?? chosen.size)}`,
              progress: p.total ? (p.sent / p.total) * 100 : undefined,
              action: 'cancel',
            }
        },
      },
    )
    void upload.result
      .then((result) => {
        if (current !== generation) return
        upload = undefined
        taskId = result.task_id
        status.value = { label: '正在安装', action: 'cancel' }
        void poll()
      })
      .catch((error) => {
        if (current !== generation) return
        upload = undefined
        if (error instanceof HttpError) {
          tracking.value = false
          busy.value = false
          status.value = { label: '上传未完成', detail: errorText(error) }
          return
        }
        status.value = { label: '正在确认上传状态' }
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
    status.value = { label: '正在取消' }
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
          action: 'recheck',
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
    taskInProgress,
    status,
    refreshGames,
    selectGame,
    loadPosters,
    restoreCurrent: () => reconcile(),
    submit,
    cancel,
    recheck,
  }
}
