<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { NModal, NSpin } from 'naive-ui'
import RemoteIcon from '../RemoteIcon.vue'
import type {
  SourceSummary,
  ScriptSourceDocument,
  ScriptSourcePromptResult,
} from '../../../../packages/contracts/generated/protocol'
import { errorText, type RemoteApi } from '../remote-api'
import type { SavedSource } from './useSources'
const props = defineProps<{
  show: boolean
  source: SourceSummary | null
  api: RemoteApi
}>()
const emit = defineEmits<{
  'update:show': [boolean]
  saved: [SavedSource]
  'after-leave': []
}>()
const code = ref(''),
  prompt = ref(''),
  error = ref(''),
  readError = ref(''),
  fileError = ref(''),
  promptMessage = ref('')
const loading = ref(false),
  saving = ref(false),
  promptLoading = ref(false),
  promptOpen = ref(false)
const promptArea = ref<HTMLElement | null>(null)
const fileInput = ref<HTMLInputElement | null>(null)
let version = 0
let promptVersion = 0
let fileVersion = 0
watch(
  () => props.show,
  (show) => {
    version++
    loading.value = false
    promptLoading.value = false
    if (!show) return
    code.value = ''
    error.value = ''
    fileError.value = ''
    promptMessage.value = ''
    promptOpen.value = false
    readError.value = ''
    if (props.source) void loadScript()
    else if (!prompt.value) void loadPrompt()
  },
)
async function loadScript() {
  if (!props.source || loading.value) return
  const current = version
  loading.value = true
  readError.value = ''
  try {
    const doc = await props.api.request<ScriptSourceDocument>(
      `/sources/${encodeURIComponent(props.source.id)}/script`,
    )
    if (version === current) code.value = doc.code
  } catch (e) {
    if (version === current) readError.value = errorText(e)
  } finally {
    if (version === current) loading.value = false
  }
}
async function loadPrompt() {
  const current = version
  const operation = ++promptVersion
  promptLoading.value = true
  promptMessage.value = ''
  try {
    const result = await props.api.request<ScriptSourcePromptResult>('/script-prompt')
    if (version === current && promptVersion === operation) prompt.value = result.prompt
  } catch (e) {
    if (version === current && promptVersion === operation) {
      promptMessage.value = `提示词读取失败：${errorText(e)}`
      promptOpen.value = true
    }
  } finally {
    if (version === current && promptVersion === operation) promptLoading.value = false
  }
}
async function copyPrompt(event: MouseEvent) {
  if (!prompt.value) {
    await loadPrompt()
    return
  }
  const current = version
  const operation = ++promptVersion
  const button = event.currentTarget as HTMLButtonElement
  promptMessage.value = ''
  button.focus({ preventScroll: true })
  try {
    if (navigator.clipboard) {
      await navigator.clipboard.writeText(prompt.value)
      if (version === current && promptVersion === operation) promptMessage.value = '已复制'
      return
    }
  } catch {
    /* HTTP or denied clipboard: select below. */
  }
  if (version !== current || promptVersion !== operation) return
  const wasOpen = promptOpen.value
  promptOpen.value = true
  await nextTick()
  if (version !== current || promptVersion !== operation) return
  promptArea.value?.focus()
  if (promptArea.value) {
    const range = document.createRange()
    range.selectNodeContents(promptArea.value)
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(range)
  }
  try {
    if (document.execCommand('copy')) {
      promptOpen.value = wasOpen
      button.focus({ preventScroll: true })
      promptMessage.value = '已复制'
      return
    }
  } catch {
    /* Selected text remains available. */
  }
  promptMessage.value = '自动复制失败，已选中提示词。请按 Ctrl/Cmd+C，或使用系统的复制操作。'
}
async function readFile(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  const current = version
  const operation = ++fileVersion
  loading.value = true
  fileError.value = ''
  error.value = ''
  try {
    const text = await file.text()
    if (version === current && fileVersion === operation) code.value = text
  } catch (e) {
    if (version === current && fileVersion === operation) fileError.value = errorText(e)
  } finally {
    if (version === current && fileVersion === operation) loading.value = false
  }
}
async function save() {
  if (saving.value || loading.value || readError.value) return
  saving.value = true
  error.value = ''
  try {
    const path = props.source
      ? `/sources/${encodeURIComponent(props.source.id)}/script`
      : '/sources'
    const result = await props.api.request<SavedSource>(
      path,
      props.source ? 'PUT' : 'POST',
      { code: code.value },
    )
    emit('update:show', false)
    emit('saved', result)
  } catch (e) {
    error.value = errorText(e)
  } finally {
    saving.value = false
  }
}
function close() {
  if (!saving.value) emit('update:show', false)
}
</script>
<template>
  <NModal
    :show="show"
    :mask-closable="!saving"
    :close-on-esc="!saving"
    @update:show="(value) => !value && close()"
    @after-leave="emit('after-leave')"
  >
    <div class="editor" role="dialog" aria-modal="true" aria-labelledby="script-dialog-title">
      <div class="panel-head">
        <div>
          <h3 id="script-dialog-title">
            {{ !source ? '导入 Lua 脚本' : source.origin === 'builtin' ? '查看内置脚本' : '编辑 Lua 脚本' }}
          </h3>
          <p class="muted small">
            {{ !source ? '选择 .lua 文件，或粘贴完整 Lua 代码。' : source.name + (source.origin === 'builtin' ? ' · 只读' : '') }}
          </p>
        </div>
        <button type="button" tabindex="0" class="btn icon-btn ghost" aria-label="关闭脚本窗口" :disabled="saving" @click="close">
          <RemoteIcon name="close" />
        </button>
      </div>
      <NSpin :show="loading">
        <div class="stack">
          <template v-if="!source">
            <div class="filebox">
              <RemoteIcon name="file" />
              <span>从当前设备选择 .lua 文件</span>
              <input ref="fileInput" class="file-input" type="file" accept=".lua,text/plain" @change="readFile" />
              <button type="button" class="btn compact" :disabled="loading || saving" @click="fileInput?.click()">选择文件</button>
            </div>
            <div v-if="fileError" class="status bad" role="alert">
              <RemoteIcon name="alert" /><div><strong>文件读取失败</strong><p>{{ fileError }}</p></div>
            </div>
            <details
              class="disclosure"
              :open="promptOpen"
              @toggle="promptOpen = ($event.target as HTMLDetailsElement).open"
            >
              <summary>AI 提示词</summary>
              <div v-if="promptMessage && !prompt" class="status warn" role="alert">
                <RemoteIcon name="alert" />
                <div>
                  <strong>无法读取提示词</strong>
                  <p>{{ promptMessage }}。你仍然可以直接导入 Lua 脚本。</p>
                </div>
              </div>
              <div class="action-row prompt-actions">
                <button type="button" class="btn compact" :disabled="promptLoading" @click="copyPrompt">
                  {{ promptLoading ? '读取中…' : !prompt ? '重新读取提示词' : '复制提示词' }}
                </button>
              </div>
              <p v-if="prompt" ref="promptArea" class="copy prompt-text" tabindex="0">{{ prompt }}</p>
              <p v-if="prompt && promptMessage" class="muted small prompt-note" role="status">{{ promptMessage }}</p>
              <p v-else-if="prompt" class="muted small prompt-note">若浏览器限制自动复制，可选中文字后手动复制。</p>
            </details>
          </template>
          <label class="label" for="lua-source">Lua 源码</label>
          <textarea
            id="lua-source"
            v-model="code"
            class="field mono"
            spellcheck="false"
            :readonly="source?.origin === 'builtin' || !!readError || loading || saving"
            :aria-invalid="error ? 'true' : undefined"
            :aria-describedby="error ? 'script-error' : undefined"
          />
          <div v-if="readError" class="status bad" role="alert">
            <RemoteIcon name="alert" />
            <div>
              <strong>脚本读取失败</strong><p>{{ readError }}</p>
              <button type="button" class="btn compact" @click="loadScript">重新读取脚本</button>
            </div>
          </div>
          <div v-if="error" id="script-error" class="status bad" role="alert">
            <RemoteIcon name="alert" />
            <div><strong>脚本未保存</strong><p>{{ error }}</p></div>
          </div>
          <div class="action-row right">
            <button v-if="source?.origin === 'builtin'" type="button" tabindex="0" class="btn primary" @click="close">关闭</button>
            <template v-else>
              <button type="button" tabindex="0" class="btn ghost" :disabled="saving" @click="close">取消</button>
              <button type="button" tabindex="0" class="btn primary" :disabled="saving || loading || !!readError" @click="save">
                {{ saving ? '保存中…' : source ? '保存脚本' : '导入脚本' }}
              </button>
            </template>
          </div>
        </div>
      </NSpin>
    </div>
  </NModal>
</template>
<style scoped>
.editor {
  background: var(--surface);
  border: 1px solid var(--line);
  border-radius: 13px;
  padding: 19px;
  width: min(650px, calc(100vw - 36px));
  max-height: min(640px, calc(100dvh - 44px));
  overflow: auto;
  box-shadow: 0 16px 44px #08091299;
}
.editor h3 { font-size: 18px; letter-spacing: -.02em; }
.editor .panel-head { align-items: flex-start; }
.editor textarea { display: block; width: 100%; resize: vertical; min-height: 126px; line-height: 1.55; }
.label { font-size: 13px; font-weight: 650; display: block; }
.file-input { display: none; }
.disclosure { border: 1px solid var(--line); border-radius: 9px; background: #1f2636; padding: 0 11px; }
.disclosure summary { cursor: pointer; padding: 10px 0; min-height: 44px; font-weight: 650; }
.prompt-actions { margin: 8px 0; }
.copy { padding: 10px; background: #121623; border: 1px solid var(--line); border-radius: 8px; color: var(--muted); max-height: 112px; overflow: auto; margin-bottom: 8px; }
.prompt-text { white-space: pre-wrap; }
.prompt-note { margin: 8px 0; }
@media (max-width: 460px) {
  .editor { width: calc(100vw - 18px); max-height: min(640px, calc(100dvh - 26px)); padding: 13px; }
}
</style>
