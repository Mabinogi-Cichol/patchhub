<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import { NButton, NInput, NModal, NSpin } from 'naive-ui'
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
const emit = defineEmits<{ 'update:show': [boolean]; saved: [SavedSource] }>()
const code = ref(''),
  prompt = ref(''),
  error = ref(''),
  promptMessage = ref('')
const loading = ref(false),
  saving = ref(false),
  promptLoading = ref(false),
  promptOpen = ref(false)
const promptArea = ref<HTMLTextAreaElement | null>(null)
let version = 0
watch(
  () => props.show,
  async (show) => {
    const current = ++version
    loading.value = false
    if (!show) return
    code.value = ''
    error.value = ''
    promptMessage.value = ''
    promptOpen.value = false
    if (props.source) {
      loading.value = true
      try {
        const doc = await props.api.request<ScriptSourceDocument>(
          `/sources/${encodeURIComponent(props.source.id)}/script`,
        )
        if (version === current) code.value = doc.code
      } catch (e) {
        if (version === current) error.value = errorText(e)
      } finally {
        if (version === current) loading.value = false
      }
    } else if (!prompt.value) void loadPrompt()
  },
)
async function loadPrompt() {
  promptLoading.value = true
  promptMessage.value = ''
  try {
    prompt.value = (
      await props.api.request<ScriptSourcePromptResult>('/script-prompt')
    ).prompt
  } catch (e) {
    promptMessage.value = `提示词读取失败：${errorText(e)}`
  } finally {
    promptLoading.value = false
  }
}
async function copyPrompt() {
  if (!prompt.value) {
    await loadPrompt()
    return
  }
  try {
    if (navigator.clipboard) {
      await navigator.clipboard.writeText(prompt.value)
      promptMessage.value = '已复制'
      return
    }
  } catch {
    /* HTTP or denied clipboard: select below. */
  }
  const wasOpen = promptOpen.value
  promptOpen.value = true
  await nextTick()
  promptArea.value?.focus()
  promptArea.value?.select()
  try {
    if (document.execCommand('copy')) {
      promptOpen.value = wasOpen
      promptMessage.value = '已复制'
      return
    }
  } catch {
    /* Selected text remains available. */
  }
  promptMessage.value = '自动复制失败，已选中提示词，可手动复制。'
}
async function readFile(event: Event) {
  const file = (event.target as HTMLInputElement).files?.[0]
  if (!file) return
  const current = ++version
  try {
    const text = await file.text()
    if (version === current) code.value = text
  } catch (e) {
    if (version === current) error.value = errorText(e)
  }
}
async function save() {
  if (saving.value || loading.value) return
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
    preset="card"
    :title="
      source
        ? `${source.origin === 'builtin' ? '查看' : '编辑'}脚本：${source.name}`
        : '导入脚本来源'
    "
    class="editor"
    :mask-closable="!saving"
    :closable="!saving"
    @update:show="(value) => !value && close()"
  >
    <NSpin :show="loading">
      <div v-if="!source" class="tools">
        <label
          >选择 Lua 文件
          <input type="file" accept=".lua,text/plain" @change="readFile"
        /></label>
        <NButton :loading="promptLoading" @click="copyPrompt">{{
          prompt ? '复制 AI 提示词' : '读取 AI 提示词'
        }}</NButton>
        <p v-if="promptMessage" role="status">{{ promptMessage }}</p>
        <details
          v-if="prompt"
          :open="promptOpen"
          @toggle="promptOpen = ($event.target as HTMLDetailsElement).open"
        >
          <summary>查看 AI 提示词</summary>
          <textarea
            ref="promptArea"
            readonly
            :value="prompt"
            aria-label="AI 提示词"
          />
        </details>
      </div>
      <label class="code-label"
        >Lua 代码<NInput
          v-model:value="code"
          type="textarea"
          :readonly="source?.origin === 'builtin'"
          :autosize="{ minRows: 14, maxRows: 22 }"
          placeholder="粘贴 Lua 代码"
      /></label>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="actions">
        <NButton @click="close">关闭</NButton
        ><NButton
          v-if="source?.origin !== 'builtin'"
          type="primary"
          :loading="saving"
          :disabled="loading"
          @click="save"
          >保存脚本</NButton
        >
      </div>
    </NSpin>
  </NModal>
</template>
<style scoped>
.editor {
  width: min(820px, calc(100vw - 32px));
  max-height: calc(100dvh - 32px);
  overflow: auto;
  background: var(--remote-surface);
}
.tools,
.code-label {
  display: grid;
  gap: 12px;
  margin-bottom: 16px;
}
.tools input {
  display: block;
  max-width: 100%;
  margin-top: 8px;
}
.tools p {
  margin: 0;
  color: var(--remote-muted);
}
textarea {
  width: 100%;
  min-height: 180px;
  background: var(--remote-control);
  color: var(--remote-text);
  border: 1px solid var(--remote-line);
}
.code-label :deep(textarea) {
  font-family: Consolas, monospace;
}
.actions {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  margin-top: 16px;
}
.error {
  color: #ff9ca9;
  overflow-wrap: anywhere;
}
</style>
