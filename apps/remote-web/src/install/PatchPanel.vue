<script setup lang="ts">
import { computed } from 'vue'
import { NAlert, NButton, NProgress, NUpload } from 'naive-ui'
import type { AlertProps, UploadFileInfo } from 'naive-ui'
import { bytes, type InstallationStatus, type RemoteGame } from './useInstallation'
type StatusAction = NonNullable<InstallationStatus['action']>
const props = defineProps<{
  game: RemoteGame
  poster?: string
  file?: File
  submittedFormat?: 'exe' | 'zip'
  status?: InstallationStatus
}>()
const emit = defineEmits<{
  file: [file: File | undefined]
  submit: []
  action: [StatusAction]
}>()
const actionLabels: Record<StatusAction, string> = {
  'cancel-upload': '取消上传',
  'cancel-install': '取消安装',
  'recheck-receipt': '重查回执',
  'recheck-task': '重查状态',
  'review-file': '返回文件确认',
  return: '返回海报墙',
}
const statusTheme: AlertProps['themeOverrides'] = {
  colorInfo: '#2c2541',
  borderInfo: '1px solid #4b3d6d',
  iconColorInfo: '#d7caff',
  titleTextColorInfo: '#d7caff',
  contentTextColorInfo: '#d7caff',
  colorSuccess: '#20342f',
  borderSuccess: '1px solid #365c4f',
  iconColorSuccess: '#8be1ba',
  titleTextColorSuccess: '#8be1ba',
  contentTextColorSuccess: '#8be1ba',
  colorWarning: '#332923',
  borderWarning: '1px solid #594538',
  iconColorWarning: '#f6ce8a',
  titleTextColorWarning: '#f6ce8a',
  contentTextColorWarning: '#f6ce8a',
  colorError: '#382430',
  borderError: '1px solid #61384e',
  iconColorError: '#ff9cab',
  titleTextColorError: '#ff9cab',
  contentTextColorError: '#ff9cab',
}
const valid = computed(
  () => !!props.file && /\.(exe|zip)$/i.test(props.file.name),
)
const fileLabel = computed(() => {
  if (props.file) return props.file.name
  if (!props.status) return 'EXE 或 ZIP'
  return props.submittedFormat
    ? `${props.submittedFormat.toUpperCase()} 补丁`
    : '已提交补丁'
})
function choose({ file }: { file: UploadFileInfo }) {
  emit('file', file.file ?? undefined)
}
</script>
<template>
  <section class="panel">
    <div class="target">
      <img
        v-if="poster"
        :key="poster"
        :src="poster"
        alt=""
        width="38"
        height="57"
        @error="($event.target as HTMLImageElement).hidden = true"
      />
      <div>
        <strong>{{ game.name }}</strong
        ><small>AppID {{ game.appid }}</small
        ><small v-if="game.library">{{ game.library }}</small>
      </div>
    </div>
    <div class="file-field">
      <span v-if="!status">补丁文件</span>
      <div class="file-summary">
        <span class="file-icon" aria-hidden="true"></span>
        <div>
          <strong>{{ fileLabel }}</strong>
          <small v-if="file">{{ valid ? bytes(file.size) : '不支持此格式' }}</small>
          <small v-else-if="!status">从当前设备上传</small>
        </div>
        <NUpload
          v-if="!status"
          :file-list="[]"
          :show-file-list="false"
          :default-upload="false"
          accept=".exe,.zip"
          @change="choose"
        >
          <NButton>{{ file ? '更换' : '选择文件' }}</NButton>
        </NUpload>
      </div>
    </div>
    <template v-if="!status">
      <NAlert v-if="file && !valid" :theme-overrides="statusTheme" type="error"
        >请选择 EXE 或 ZIP 文件。</NAlert
      >
      <NAlert title="将覆盖同名文件" :theme-overrides="statusTheme" type="warning"
        >覆盖发生在宿主的游戏目录。</NAlert
      >
      <NButton type="primary" block :disabled="!valid" @click="emit('submit')"
        >确认上传并安装</NButton
      >
    </template>
    <template v-else>
      <NAlert
        class="status"
        :data-tone="status.tone ?? 'info'"
        :title="status.label"
        :type="status.tone ?? 'info'"
        :theme-overrides="statusTheme"
        :aria-live="status.tone === 'error' ? 'assertive' : 'polite'"
      >{{ status.detail }}</NAlert>
      <template v-if="status.progress != null">
        <NProgress
          type="line"
          :percentage="Math.round(status.progress)"
          :show-indicator="false"
          :aria-label="status.label"
        />
        <div class="progress-meta">
          <span>{{ status.progressText }}</span>
          <span>{{ Math.round(status.progress) }}%</span>
        </div>
      </template>
      <small v-else-if="status.progressText">{{ status.progressText }}</small>
      <NButton
        v-if="status.action"
        class="task-action"
        block
        @click="emit('action', status.action)"
        >{{ actionLabels[status.action] }}</NButton
      >
      <NButton
        v-if="status.allowRetry"
        class="task-action"
        block
        @click="emit('action', 'review-file')"
        >返回文件确认</NButton
      >
    </template>
  </section>
</template>
<style scoped>
.panel {
  display: grid;
  gap: 12px;
  color: var(--remote-text);
}
small,
.progress-meta {
  color: var(--remote-muted);
  font-size: 13px;
}
.target,
.file-summary {
  padding: 10px;
  border: 1px solid var(--remote-line);
  border-radius: 9px;
  overflow-wrap: anywhere;
}
.target,
.file-summary {
  display: flex;
  align-items: center;
  gap: 9px;
}
.target {
  background: #131823;
}
.target img {
  flex: none;
  border-radius: 4px;
  object-fit: cover;
}
.target strong,
.file-summary strong,
small {
  display: block;
}
.file-summary {
  border-style: dashed;
  border-color: #57627b;
}
.file-summary > div:first-of-type {
  flex: 1;
  min-width: 0;
}
.file-icon {
  position: relative;
  flex: 0 0 12px;
  height: 15px;
  border: 1.5px solid var(--remote-text);
  border-radius: 2px;
}
.file-icon::after {
  content: '';
  position: absolute;
  top: 6px;
  left: 2px;
  width: 5px;
  height: 1px;
  background: currentColor;
  box-shadow: 0 3px currentColor;
}
.file-summary :deep(.n-upload) {
  flex: none;
  width: auto;
}
.file-field {
  display: grid;
  gap: 6px;
}
.file-field > span {
  font-size: 13px;
  font-weight: 650;
}
.progress-meta {
  display: flex;
  justify-content: space-between;
  gap: 8px;
}
.status {
  overflow-wrap: anywhere;
}
.status :deep(.n-alert-body__content) {
  font-size: 13px;
}
.panel .task-action {
  background: var(--remote-control);
}
</style>
