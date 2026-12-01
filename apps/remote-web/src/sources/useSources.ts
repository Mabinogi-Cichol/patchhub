import { onUnmounted, reactive, ref } from 'vue'
import type {
  SourceSummary,
  SourceProgressEvent,
  SourceUpdateResult,
  AddSourceResult,
} from '../../../../packages/contracts/generated/protocol'
import {
  errorText,
  type RemoteApi,
  type TaskSnapshot,
  type RemoteError,
} from '../remote-api'

type Feedback = {
  id?: string
  label: string
  action: '更新' | '取消' | '重查'
  busy?: boolean
  locked?: boolean
  detail?: string
  timer?: number
}
type TaskRef = { source_id: string; task_id: string }
type SourceTask = TaskSnapshot<SourceProgressEvent, SourceUpdateResult>
export type SavedSource = AddSourceResult & {
  task_id?: string
  task_error?: RemoteError
}

export function sourceWarning(status: string) {
  const labels: Record<string, string> = {
    source_offline_cached: '离线，缓存可用',
    source_browser_verification_required: '等待站点验证',
    source_age_verification_required: '等待站点验证',
    source_partial: '索引更新不完整',
    failed: '更新失败',
    source_refresh_failed: '更新失败',
  }
  return (
    labels[status] ||
    (/^discovery_http_\d{3}$/.test(status) ? '来源请求失败' : '')
  )
}
export function lastCheck(seconds: number | null) {
  if (!seconds) return '尚未检查'
  const date = new Date(seconds * 1000)
  const time = date.toDateString() === new Date().toDateString()
    ? date.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' })
    : date.toLocaleString('zh-CN')
  return `最近检查 ${time}`
}
function progressLabel(p: SourceProgressEvent | null) {
  switch (p?.phase) {
    case 'index':
      return '正在读取索引'
    case 'details':
      return '准备匹配游戏'
    case 'matched':
      return p.total > 0 ? `匹配游戏 ${p.completed}/${p.total}` : '匹配游戏'
    case 'browser_verification':
      return '等待站点验证'
    case 'browser_collect':
      return '正在读取来源列表'
    default:
      return p?.phase ? '正在更新' : '正在启动'
  }
}
export function useSources(api: RemoteApi, initialSources: SourceSummary[]) {
  const sources = ref(initialSources)
  const feedback = reactive<Record<string, Feedback>>({})
  const notice = ref<{ title: string; warning: boolean; detail?: string }>()
  const loading = ref(false)
  const updatingAll = ref(false)
  const listError = ref('')
  let listRequest = 0
  function message(title: string, warning = false, detail?: string) {
    notice.value = { title, warning, detail }
  }
  function clear(id: string) {
    window.clearTimeout(feedback[id]?.timer)
    delete feedback[id]
  }
  function set(id: string, value: Feedback) {
    window.clearTimeout(feedback[id]?.timer)
    feedback[id] = value
    return feedback[id]
  }
  async function refresh() {
    const request = ++listRequest
    const data = await api.request<{ sources: SourceSummary[] }>('/sources')
    if (request !== listRequest) return
    sources.value = data.sources
    listError.value = ''
    const present = new Set(data.sources.map((s) => s.id))
    for (const id of Object.keys(feedback)) if (!present.has(id)) clear(id)
  }
  async function refreshList() {
    loading.value = true
    try {
      await refresh()
      message('列表已刷新')
    } catch (e) {
      listError.value = errorText(e)
      notice.value = undefined
    } finally {
      loading.value = false
    }
  }
  async function mutate(path: string, method: 'PUT' | 'DELETE', body?: object) {
    await api.request(path, method, body)
    const title = method === 'DELETE' ? '来源已删除' : '设置已保存'
    try {
      await refresh()
      message(title)
      return true
    } catch (e) {
      message(title, true, `暂时无法刷新列表，可点击「刷新」核对结果。${errorText(e)}`)
      return false
    }
  }
  function schedule(id: string, state: Feedback) {
    state.timer = window.setTimeout(() => void poll(id, state), 1000)
  }
  async function poll(id: string, state: Feedback) {
    if (feedback[id] !== state) return
    try {
      const task = await api.request<SourceTask>(
        `/tasks/${encodeURIComponent(state.id!)}`,
      )
      if (feedback[id] === state) await apply(id, task)
    } catch (e) {
      if (feedback[id] === state)
        set(id, {
          id: state.id,
          label: '任务状态读取失败',
          action: '重查',
          detail: errorText(e),
        })
    }
  }
  async function apply(id: string, task: SourceTask) {
    if (task.running) {
      const failure = task.control_error
      const cancelling = task.cancel_requested && !failure
      const state = set(id, {
        id: task.task_id,
        action: '取消',
        busy: true,
        locked: cancelling,
        label: failure
          ? '取消失败'
          : cancelling
            ? '正在取消'
            : progressLabel(task.progress),
        detail: failure?.detail || failure?.code,
      })
      schedule(id, state)
      return
    }
    const status = task.result?.status?.code ?? ''
    const cancelled = task.error
      ? ['cancelled', 'task_cancelled', 'user_cancelled'].includes(
          task.error.code,
        )
      : task.cancel_requested && !task.result
    const warning = cancelled
      ? ''
      : task.error
        ? '更新失败'
        : sourceWarning(status)
    const state = set(id, {
      id: task.task_id,
      action: '更新',
      label:
        warning ||
        (cancelled
          ? '已取消'
          : status === 'source_not_modified'
            ? '无变化'
            : '已更新'),
      detail: warning
        ? task.error?.detail || task.error?.code || status
        : undefined,
    })
    if (!warning)
      state.timer = window.setTimeout(() => {
        if (feedback[id] === state) clear(id)
      }, 3000)
    try {
      await refresh()
    } catch (e) {
      if (feedback[id] === state)
        message(
          `任务已结束，但刷新来源失败：${errorText(e)}。请点击刷新列表。`,
          true,
        )
    }
  }
  function track({ source_id, task_id }: TaskRef) {
    if (feedback[source_id]?.id === task_id) return
    const state = set(source_id, {
      id: task_id,
      label: '正在启动',
      action: '取消',
      busy: true,
    })
    void poll(source_id, state)
  }
  async function act(id: string) {
    const current = feedback[id]
    if (current?.locked) return
    if (current?.action === '重查') {
      const state = set(id, { ...current, label: '查询任务状态', locked: true })
      await poll(id, state)
      return
    }
    if (current?.action === '取消') {
      const state = set(id, {
        ...current,
        label: '正在取消',
        detail: undefined,
        locked: true,
      })
      try {
        const task = await api.request<SourceTask>(
          `/tasks/${encodeURIComponent(current.id!)}/cancel`,
          'POST',
        )
        if (feedback[id] === state) await apply(id, task)
      } catch (e) {
        if (feedback[id] === state) {
          const running = set(id, {
            ...current,
            label: '取消失败',
            detail: errorText(e),
          })
          schedule(id, running)
        }
      }
      return
    }
    const state = set(id, {
      action: '更新',
      label: '正在启动',
      busy: true,
      locked: true,
    })
    try {
      const result = await api.request<{ task_id: string }>(
        `/sources/${encodeURIComponent(id)}/updates`,
        'POST',
        { force: false },
      )
      if (feedback[id] === state)
        track({ source_id: id, task_id: result.task_id })
    } catch (e) {
      if (feedback[id] === state)
        set(id, { action: '更新', label: '更新未启动', detail: errorText(e) })
    }
  }
  async function updateAll() {
    if (updatingAll.value) return
    updatingAll.value = true
    notice.value = undefined
    try {
      const result = await api.request<{ tasks: TaskRef[] }>(
        '/updates',
        'POST',
        { force: false },
      )
      result.tasks.forEach(track)
      if (!result.tasks.length) message('没有需要更新的来源')
    } catch (e) {
      message('批量更新未启动', true, errorText(e))
    } finally {
      updatingAll.value = false
    }
  }
  async function saved(result: SavedSource) {
    if (result.task_id)
      track({ source_id: result.rule.id, task_id: result.task_id })
    if (result.task_error)
      set(result.rule.id, {
        label: '首次更新未启动',
        action: '更新',
        detail: result.task_error.detail || result.task_error.code,
      })
    try {
      await refresh()
      message('脚本已保存', !!result.task_error, result.task_error
        ? '首次更新未能启动，可以在该来源手动点「更新」。'
        : undefined)
    } catch (e) {
      message('脚本已保存', true, `暂时无法刷新列表，可点击「刷新」核对结果。${errorText(e)}`)
    }
  }
  onUnmounted(() => {
    Object.keys(feedback).forEach(clear)
  })
  return {
    sources,
    feedback,
    notice,
    loading,
    updatingAll,
    listError,
    refreshList,
    mutate,
    act,
    updateAll,
    saved,
    clear,
  }
}
