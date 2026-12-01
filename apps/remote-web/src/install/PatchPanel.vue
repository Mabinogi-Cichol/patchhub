<script setup lang="ts">
import { computed } from 'vue'
import { NAlert, NButton, NProgress, NUpload } from 'naive-ui'
import type { UploadFileInfo } from 'naive-ui'
import { bytes, type RemoteGame } from './useInstallation'
const props = defineProps<{
  game?: RemoteGame
  poster?: string
  file?: File
  busy: boolean
  status?: {
    label: string
    detail?: string
    progress?: number
    action?: 'cancel' | 'recheck'
  }
}>()
const emit = defineEmits<{
  file: [file: File | undefined]
  submit: []
  cancel: []
  recheck: []
}>()
const valid = computed(
  () => !!props.file && /\.(exe|zip)$/i.test(props.file.name),
)
function choose({ file }: { file: UploadFileInfo }) {
  emit('file', file.file ?? undefined)
}
</script>
<template>
  <section class="panel">
    <h2>{{ status ? '安装状态' : '安装到所选游戏' }}</h2>
    <p v-if="!game" class="muted">从海报墙选择一个游戏。</p>
    <template v-else>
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
      <div class="file-summary">
        <div>
          <strong>{{ file?.name ?? 'EXE 或 ZIP' }}</strong
          ><small>{{ file ? bytes(file.size) : '从当前设备上传' }}</small>
        </div>
        <NUpload
          v-if="!busy"
          :file-list="[]"
          :show-file-list="false"
          :default-upload="false"
          accept=".exe,.zip"
          @change="choose"
        >
          <NButton>{{ file ? '更换' : '选择文件' }}</NButton>
        </NUpload>
      </div>
      <template v-if="!busy">
        <NAlert v-if="file && !valid" type="error" role="alert"
          >请选择 EXE 或 ZIP 文件。</NAlert
        >
        <NAlert v-if="valid" title="将覆盖同名文件" type="warning"
          >覆盖发生在宿主的游戏目录。</NAlert
        >
        <NButton type="primary" block :disabled="!valid" @click="emit('submit')"
          >确认上传并安装</NButton
        >
      </template>
    </template>
    <div v-if="status" class="status">
      <strong role="status">{{ status.label }}</strong>
      <p v-if="status.detail">{{ status.detail }}</p>
      <NProgress
        v-if="status.progress != null"
        type="line"
        :percentage="Math.round(status.progress)"
      />
      <NButton v-if="status.action === 'cancel'" @click="emit('cancel')">{{
        status.label === '正在上传' ? '取消上传' : '取消安装'
      }}</NButton>
      <NButton v-if="status.action === 'recheck'" @click="emit('recheck')"
        >重查状态</NButton
      >
    </div>
  </section>
</template>
<style scoped>
.panel {
  display: grid;
  gap: 12px;
  padding: 16px;
  color: var(--remote-text);
}
h2 {
  font-size: 17px;
}
.muted,
small,
.status p {
  color: var(--remote-muted);
  font-size: 13px;
}
.target,
.file-summary,
.status {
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
  justify-content: space-between;
  border-style: dashed;
  border-color: #57627b;
}
.file-summary :deep(.n-upload) {
  flex: none;
  width: auto;
}
.status {
  display: grid;
  gap: 8px;
  background: var(--remote-control);
}
</style>
