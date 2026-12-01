export type RemoteError = { code: string; detail?: string | null }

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
  format: 'exe' | 'zip'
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
  unauthorized: '访问密钥错误或已失效',
  installer_busy: '宿主正在安装或接收其他补丁',
  upload_storage_full: '宿主暂存空间不足',
  remote_closed: '宿主已结束 Remote 会话',
}

export class HttpError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    readonly detail?: string | null,
  ) {
    const label = errorLabels[code] ?? code
    super(detail && detail !== code ? `${label}：${detail}` : label)
  }
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}

function httpError(status: number, data: unknown): HttpError {
  if (status === 401) return new HttpError(status, 'unauthorized')
  const error = data as Partial<RemoteError> | null
  return new HttpError(
    status,
    typeof error?.code === 'string' ? error.code : `HTTP ${status}`,
    typeof error?.detail === 'string' ? error.detail : undefined,
  )
}

export function createRemoteApi(
  accessKey: string,
  onUnauthorized?: () => void,
): RemoteApi {
  const controller = new AbortController()
  const uploads = new Set<XMLHttpRequest>()
  const authorization = `Bearer ${accessKey}`
  let writes: Promise<unknown> = Promise.resolve()

  function rejectHttp(status: number, data: unknown): HttpError {
    if (status === 401 && !controller.signal.aborted) onUnauthorized?.()
    return httpError(status, data)
  }

  return {
    request<T>(
      path: string,
      method: Method = 'GET',
      body?: object,
    ): Promise<T> {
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
        if (!response.ok) {
          const error = await response.json().catch(() => null)
          throw rejectHttp(response.status, error)
        }
        return (await response.json()) as T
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
        xhr.open(
          'POST',
          `/api/games/${encodeURIComponent(input.gameId)}/installations`,
        )
        xhr.setRequestHeader('Authorization', authorization)
        xhr.setRequestHeader('Content-Type', 'application/octet-stream')
        xhr.setRequestHeader('X-Patch-Format', input.format)
        xhr.setRequestHeader('X-Submission-Id', input.submissionId)
        xhr.responseType = 'json'
        xhr.addEventListener('loadend', () => uploads.delete(xhr), {
          once: true,
        })
        xhr.upload.onprogress = (event) =>
          events.onProgress({
            sent: event.loaded,
            total: event.lengthComputable ? event.total : null,
          })
        xhr.upload.onload = () =>
          events.onProgress({ sent: input.file.size, total: input.file.size })
        xhr.onload = () => {
          const data = xhr.response
          if (
            xhr.status === 202 &&
            typeof data?.task_id === 'string' &&
            data.task_id
          ) {
            resolve({ task_id: data.task_id })
          } else if (
            (xhr.status >= 400 && typeof data?.code === 'string') ||
            xhr.status === 401
          ) {
            reject(rejectHttp(xhr.status, data))
          } else {
            reject(new Error('无法确认宿主的上传响应'))
          }
        }
        xhr.onerror = () => reject(new Error('上传连接已中断'))
        xhr.onabort = () => reject(new DOMException('已停止传输', 'AbortError'))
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
