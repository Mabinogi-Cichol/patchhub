import { useI18n } from '../i18n'
import { onUnmounted, reactive, ref } from 'vue'
import type { AddSourceResult, SourceSummary, SourceProgressEvent, SourceUpdateResult } from '../../../../packages/contracts/generated/protocol'
import { errorText, isCancellation, taskPath, type RemoteApi, type RemoteError, type TaskSnapshot } from '../remote-api'

const { locale, t } = useI18n()

type Feedback = {
  id?: string
  label: string
  action: 'update' | 'cancel' | 'recheck'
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

const warningLabels: Partial<Record<string, string>> = {
  source_offline_cached: 'sources.offline',
  source_browser_verification_required: 'sources.verification',
  source_age_verification_required: 'sources.verification',
  source_partial: 'sources.partial',
  failed: 'sources.updateFailed',
  source_refresh_failed: 'sources.updateFailed',
}
export function sourceWarning(status: string) {
  const key = Object.hasOwn(warningLabels, status) ? warningLabels[status] : undefined
  return key ? t(key) : (/^discovery_http_\d{3}$/.test(status) ? t('sources.requestFailed') : '')
}
export function lastCheck(seconds: number | null) {
  if (!seconds) return t('sources.neverChecked')
  const date = new Date(seconds * 1000)
  const time = date.toDateString() === new Date().toDateString()
    ? date.toLocaleTimeString(locale.value, { hour: '2-digit', minute: '2-digit' })
    : date.toLocaleString(locale.value)
  return t('sources.lastChecked', { time })
}
const progressLabels: Partial<Record<string, string>> = {
  index: 'sources.readIndex',
  details: 'sources.prepareMatch',
  browser_verification: 'sources.verification',
  browser_collect: 'sources.readList',
}
function progressLabel(progress: SourceProgressEvent | null) {
  if (!progress?.phase) return t('sources.starting')
  if (progress.phase === 'matched')
    return progress.total > 0 ? t('sources.matchProgress', { done: progress.completed, total: progress.total }) : t('sources.matching')
  return t(progressLabels[progress.phase] ?? 'sources.updating')
}
export function useSources(api: RemoteApi, initialSources: SourceSummary[]) {
  const sources = ref(initialSources)
  const feedback = reactive<Record<string, Feedback>>({})
  const notice = ref<{ title: string; warning: boolean; detail?: string }>()
  const loading = ref(false)
  const updatingAll = ref(false)
  const listError = ref('')
  let listRequest = 0
  function message(title: string, warning = false, detail?: () => string, params?: Record<string, string>) {
    notice.value = { get title() { return t(title, params) }, warning, get detail() { return detail?.() } }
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
      message('sources.refreshed')
    } catch (e) {
      listError.value = errorText(e)
      notice.value = undefined
    } finally {
      loading.value = false
    }
  }
  async function refreshAfterChange(title: string, detail?: () => string) {
    try {
      await refresh()
      message(title, !!detail, detail)
      return true
    } catch (e) {
      message(title, true, () => t('sources.refreshAfterChangeFailed', { error: errorText(e) }))
      return false
    }
  }
  async function mutate(path: string, method: 'PUT' | 'DELETE', body?: object) {
    await api.request(path, method, body)
    return refreshAfterChange(method === 'DELETE' ? 'sources.deleted' : 'sources.settingsSaved')
  }
  function schedule(id: string, state: Feedback) {
    state.timer = window.setTimeout(() => void poll(id, state), 1000)
  }
  async function poll(id: string, state: Feedback, cancelFrom?: Feedback) {
    if (feedback[id] !== state) return
    const path = taskPath(state.id!)
    try {
      const task = cancelFrom
        ? await api.request<SourceTask>(`${path}/cancel`, 'POST')
        : await api.request<SourceTask>(path)
      if (feedback[id] === state) await apply(id, task)
    } catch (e) {
      if (feedback[id] !== state) return
      const detail = errorText(e)
      if (cancelFrom) {
        schedule(id, set(id, { ...cancelFrom, get label() { return t('shared.cancelFailed') }, detail }))
      } else {
        set(id, {
          id: state.id,
          get label() { return t('sources.taskReadFailed') },
          action: 'recheck',
          detail,
        })
      }
    }
  }
  async function apply(id: string, task: SourceTask) {
    if (task.running) {
      const failure = task.control_error
      const cancelling = task.cancel_requested && !failure
      schedule(id, set(id, {
        id: task.task_id,
        action: 'cancel',
        busy: true,
        locked: cancelling,
        get label() { return failure ? t('shared.cancelFailed') : cancelling ? t('sources.cancelling') : progressLabel(task.progress) },
        detail: failure?.detail || failure?.code,
      }))
      return
    }
    const status = task.result?.status?.code ?? ''
    const cancelled = task.error ? isCancellation(task.error) : task.cancel_requested && !task.result
    const warning = () => cancelled ? '' : task.error ? t('sources.updateFailed') : sourceWarning(status)
    const result = status === 'source_not_modified' ? 'sources.unchanged' : 'sources.updated'
    const state = set(id, {
      id: task.task_id,
      action: 'update',
      get label() { return warning() || t(cancelled ? 'sources.cancelled' : result) },
      detail: warning() ? task.error?.detail || task.error?.code || status : undefined,
    })
    if (!warning())
      state.timer = window.setTimeout(() => {
        if (feedback[id] === state) clear(id)
      }, 3000)
    try {
      await refresh()
    } catch (e) {
      if (feedback[id] === state)
        message('sources.taskRefreshFailed', true, undefined, { error: errorText(e) })
    }
  }
  function track({ source_id, task_id }: TaskRef) {
    if (feedback[source_id]?.id === task_id) return
    const state = set(source_id, {
      id: task_id,
      get label() { return t('sources.starting') },
      action: 'cancel',
      busy: true,
    })
    void poll(source_id, state)
  }
  async function act(id: string) {
    const current = feedback[id]
    if (current?.locked) return
    if (current?.action === 'recheck') {
      const state = set(id, { ...current, get label() { return t('sources.checkingTask') }, locked: true })
      return poll(id, state)
    }
    if (current?.action === 'cancel') {
      const state = set(id, {
        ...current,
        get label() { return t('sources.cancelling') },
        detail: undefined,
        locked: true,
      })
      return poll(id, state, current)
    }
    const state = set(id, {
      action: 'update',
      get label() { return t('sources.starting') },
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
        set(id, { action: 'update', get label() { return t('sources.updateNotStarted') }, detail: errorText(e) })
    }
  }
  async function updateAll() {
    if (updatingAll.value) return
    updatingAll.value = true
    notice.value = undefined
    try {
      const result = await api.request<{ tasks: TaskRef[] }>('/updates', 'POST', { force: false })
      result.tasks.forEach(track)
      if (!result.tasks.length) message('sources.nothingToUpdate')
    } catch (e) {
      message('sources.bulkUpdateNotStarted', true, () => errorText(e))
    } finally {
      updatingAll.value = false
    }
  }
  async function saved(result: SavedSource) {
    if (result.task_id)
      track({ source_id: result.rule.id, task_id: result.task_id })
    if (result.task_error)
      set(result.rule.id, {
        get label() { return t('sources.firstUpdateNotStarted') },
        action: 'update',
        detail: result.task_error.detail || result.task_error.code,
      })
    await refreshAfterChange('sources.scriptSaved', result.task_error
      ? () => t('sources.firstUpdateHelp')
      : undefined)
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
