import { t } from './i18n'
export type RemoteError = { code: string; detail?: string | null }

const cancellationCodes = ['cancelled', 'task_cancelled', 'user_cancelled']
export function isCancellation(error: RemoteError): boolean {
  return cancellationCodes.includes(error.code)
}

export function taskPath(id: string): string {
  return `/tasks/${encodeURIComponent(id)}`
}

export type TaskSnapshot<Progress, Result> = {
  task_id: string
  running: boolean
  cancel_requested: boolean
  progress: Progress | null
  result: Result | null
  error: RemoteError | null
  control_error: RemoteError | null
}

type Method = 'GET' | 'POST' | 'PUT' | 'DELETE'
type PatchUpload = {
  gameId: string
  format: 'exe' | 'zip' | '7z'
  file: File
  submissionId: string
}
type UploadProgress = { sent: number; total: number | null }

export interface RemoteApi {
  request<T>(path: string, method?: Method, body?: object): Promise<T>
  uploadPatch(
    input: PatchUpload,
    events: { onProgress(progress: UploadProgress): void },
  ): {
    result: Promise<{ task_id: string }>
    cancel(): void
  }
  dispose(): void
}

const errorLabels: Record<string, string> = {
  unauthorized: 'api.unauthorized',
  installer_busy: 'api.installerBusy',
  upload_storage_full: 'api.storageFull',
  remote_closed: 'api.remoteClosed',
}

export class HttpError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    readonly detail?: string | null,
  ) {
    super(formatHttpError(code, detail))
  }
}

function formatHttpError(code: string, detail?: string | null) {
  const label = Object.hasOwn(errorLabels, code) ? t(errorLabels[code]) : code
  return detail && detail !== code ? t('api.errorDetail', { label, detail }) : label
}

export function errorText(error: unknown): string {
  if (error instanceof HttpError) return formatHttpError(error.code, error.detail)
  return error instanceof Error ? error.message : String(error)
}

export function createRemoteApi(accessKey: string, onUnauthorized?: () => void): RemoteApi {
  const controller = new AbortController()
  const uploads = new Set<XMLHttpRequest>()
  const authorization = `Bearer ${accessKey}`
  let writes: Promise<unknown> = Promise.resolve()

  function rejectHttp(status: number, error: Partial<RemoteError> | null): HttpError {
    if (status === 401) {
      if (!controller.signal.aborted) onUnauthorized?.()
      return new HttpError(status, 'unauthorized')
    }
    const code = typeof error?.code === 'string' ? error.code : `HTTP ${status}`
    const detail = typeof error?.detail === 'string' ? error.detail : undefined
    return new HttpError(status, code, detail)
  }

  return {
    request<T>(path: string, method: Method = 'GET', body?: object): Promise<T> {
      const send = async (): Promise<T> => {
        const response = await fetch(`/api${path}`, {
          method,
          signal: controller.signal,
          headers: {
            Authorization: authorization,
            ...(body ? { 'Content-Type': 'application/json' } : {}),
          },
          body: body ? JSON.stringify(body) : undefined,
        })
        if (!response.ok) throw rejectHttp(response.status, await response.json().catch(() => null))
        return response.json()
      }
      if (method === 'GET') return send()
      const result = writes.then(send)
      writes = result.catch(() => {})
      return result
    },

    uploadPatch(input, events) {
      const xhr = new XMLHttpRequest()
      const result = new Promise<{ task_id: string }>((resolve, reject) => {
        controller.signal.throwIfAborted()
        xhr.open('POST', `/api/games/${encodeURIComponent(input.gameId)}/installations`)
        xhr.setRequestHeader('Authorization', authorization)
        xhr.setRequestHeader('Content-Type', 'application/octet-stream')
        xhr.setRequestHeader('X-Patch-Format', input.format)
        xhr.setRequestHeader('X-Submission-Id', input.submissionId)
        xhr.responseType = 'json'
        xhr.onloadend = () => uploads.delete(xhr)
        xhr.upload.onprogress = (event) =>
          events.onProgress({
            sent: event.loaded,
            total: event.lengthComputable ? event.total : null,
          })
        xhr.upload.onload = () =>
          events.onProgress({ sent: input.file.size, total: input.file.size })
        xhr.onload = () => {
          const data = xhr.response
          if (xhr.status === 202 && typeof data?.task_id === 'string' && data.task_id) {
            resolve({ task_id: data.task_id })
          } else if (xhr.status === 401 || (xhr.status >= 400 && typeof data?.code === 'string')) {
            reject(rejectHttp(xhr.status, data))
          } else {
            reject(new Error(t('api.unknownUploadResponse')))
          }
        }
        xhr.onerror = () => reject(new Error(t('api.uploadDisconnected')))
        xhr.onabort = () => reject(new DOMException(t('api.transferStopped'), 'AbortError'))
        xhr.send(input.file)
        uploads.add(xhr)
      })
      return { result, cancel: () => xhr.abort() }
    },

    dispose() {
      controller.abort()
      for (const xhr of uploads) xhr.abort()
    },
  }
}
