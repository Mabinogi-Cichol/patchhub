<script setup lang="ts">
import { t } from '../i18n'
import { computed, ref } from 'vue'
import RemoteIcon from '../RemoteIcon.vue'
import { bytes, type InstallationStatus, type RemoteGame } from './useInstallation'
type StatusAction = NonNullable<InstallationStatus['action']>
const props = defineProps<{
  game: RemoteGame
  poster?: string
  file?: File
  submittedFormat?: 'exe' | 'zip' | '7z'
  status?: InstallationStatus
  busy: boolean
}>()
const emit = defineEmits<{
  file: [file: File | undefined]
  submit: []
  action: [StatusAction]
}>()
const actionLabels: Record<StatusAction, string> = {
  'cancel-upload': 'install.cancelUpload',
  'cancel-install': 'install.cancelInstall',
  'recheck-receipt': 'install.recheckReceipt',
  'recheck-task': 'install.recheckStatus',
  'review-file': 'install.reviewFile',
  return: 'install.backToGames',
}
const valid = computed(
  () => !!props.file && /\.(exe|zip|7z)$/i.test(props.file.name),
)
const fileInput = ref<HTMLInputElement>()
const fileLabel = computed(() => {
  if (props.file) return props.file.name
  if (!props.status) return t('install.formats')
  return props.submittedFormat
    ? t('install.formatPatch', { format: props.submittedFormat.toUpperCase() })
    : t('install.submittedPatch')
})
function choose(event: Event) {
  const input = event.target as HTMLInputElement
  emit('file', input.files?.[0])
  input.value = ''
}
</script>
<template>
  <section class="stack panel">
    <div class="tile">
      <img v-if="poster" :key="poster" :src="poster" alt="" @error="($event.target as HTMLImageElement).hidden = true" />
      <div v-else class="tile-thumb"><RemoteIcon name="image" /></div>
      <div>
        <strong>{{ game.name }}</strong>
        <small>AppID {{ game.appid }}<template v-if="game.library"> · {{ game.library }}</template></small>
      </div>
    </div>
    <div class="stack">
      <div>
        <span v-if="!status" class="label">{{ t('install.patchFile') }}</span>
        <div class="filebox">
          <RemoteIcon name="file" />
          <span>
            <strong>{{ fileLabel }}</strong>
            <small v-if="file" class="muted">{{ valid ? bytes(file.size) : t('install.unsupportedFormat') }}</small>
            <small v-else-if="!status" class="muted">{{ t('install.uploadHint') }}</small>
          </span>
          <template v-if="!status">
            <input ref="fileInput" hidden type="file" accept=".exe,.zip,.7z" @change="choose" />
            <button type="button" class="btn compact" @click="fileInput?.click()">{{ file ? t('install.changeFile') : t('shared.chooseFile') }}</button>
          </template>
        </div>
      </div>
      <template v-if="!status">
        <div v-if="file && !valid" class="status bad" role="alert">
          <RemoteIcon name="alert" /><div><strong>{{ t('install.chooseSupportedFile') }}</strong></div>
        </div>
        <div class="status warn">
          <RemoteIcon name="alert" />
          <div><strong>{{ t('install.overwrite') }}</strong><p>{{ t('install.overwriteDetail') }}</p></div>
        </div>
        <button class="btn primary block" :disabled="!valid || busy" @click="emit('submit')">
          <RemoteIcon name="upload" />{{ t('install.confirmUpload') }}
        </button>
      </template>
      <template v-else>
        <div
          class="status"
          :class="{ good: status.tone === 'success', warn: status.tone === 'warning', bad: status.tone === 'error', info: !status.tone || status.tone === 'info' }"
          :data-tone="status.tone ?? 'info'"
          :role="status.tone === 'error' ? 'alert' : 'status'"
        >
          <RemoteIcon :name="status.tone === 'success' ? 'check' : !status.tone || status.tone === 'info' ? 'file' : 'alert'" />
          <div><strong>{{ status.label }}</strong><p v-if="status.detail">{{ status.detail }}</p></div>
        </div>
        <template v-if="status.progress != null">
          <div
            class="progress"
            role="progressbar"
            :aria-label="status.label"
            :aria-valuenow="Math.round(status.progress)"
            aria-valuemin="0"
            aria-valuemax="100"
          >
            <i :style="{ transform: `scaleX(${status.progress / 100})` }"></i>
          </div>
          <div class="progress-meta"><span>{{ status.progressText }}</span><span>{{ Math.round(status.progress) }}%</span></div>
        </template>
        <small v-else-if="status.progressText" class="muted">{{ status.progressText }}</small>
        <button v-if="status.action" class="btn block" @click="emit('action', status.action)">{{ t(actionLabels[status.action]) }}</button>
        <button v-if="status.allowRetry" class="btn block" @click="emit('action', 'review-file')">{{ t('install.reviewFile') }}</button>
      </template>
    </div>
  </section>
</template>
<style scoped>
.panel {
  min-width: 0;
}
.tile {
  display: flex;
  gap: 11px;
  align-items: center;
  padding: 10px;
  background: #131823;
  border-radius: 9px;
  border: 1px solid #323a4b;
  min-width: 0;
}
.tile img,.tile-thumb {
  width: 37px;
  height: 56px;
  border-radius: 4px;
  object-fit: cover;
  flex: none;
}
.tile-thumb {
  display: grid;
  place-items: center;
  background: var(--control);
}
.tile strong,.tile small {
  display: block;
  overflow-wrap: anywhere;
}
.tile small {
  color: var(--muted);
  margin-top: 2px;
  font-size: 11px;
}
.progress {
  height: 7px;
  border-radius: 10px;
  background: #36314d;
  overflow: hidden;
}
.progress i {
  display: block;
  background: var(--primary);
  height: 100%;
  border-radius: 10px;
  transition: transform 200ms var(--out);
  transform-origin: left;
}
.progress-meta {
  display: flex;
  justify-content: space-between;
  gap: 6px;
  font-size: 12px;
  color: var(--muted);
}
</style>
