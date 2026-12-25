<script setup lang="ts">
import { useI18n } from '../i18n'
import { computed, nextTick, ref } from 'vue'
import { NDrawer, NModal } from 'naive-ui'
import type { SourceSummary } from '../../../../packages/contracts/generated/protocol'
import { errorText, type RemoteApi } from '../remote-api'
import RemoteIcon from '../RemoteIcon.vue'
import ScriptEditor from './ScriptEditor.vue'
import { lastCheck, sourceWarning, useSources } from './useSources'

const { locale, t } = useI18n()
const domainList = computed(() => new Intl.ListFormat(locale.value, { type: 'unit' }))
const props = defineProps<{ api: RemoteApi; initialSources: SourceSummary[] }>()
const { sources, feedback, notice, loading, updatingAll, listError, refreshList, mutate, act, updateAll, saved, clear } = useSources(props.api, props.initialSources)
const managedId = ref<string | null>(null)
const drawer = ref(false), editor = ref(false), deleting = ref(false), settingBusy = ref(false)
const drawerCovered = ref(false)
const editorSource = ref<SourceSummary | null>(null)
const name = ref(''), interval = ref<number | null>(0), enabled = ref(false), settingError = ref<() => string>()
const partialSave = ref(false)
const deleteError = ref('')
const deleteTarget = ref('')
const cancelDelete = ref<HTMLButtonElement | null>(null)
const confirmDelete = ref<HTMLButtonElement | null>(null)
const scriptButton = ref<HTMLButtonElement | null>(null)
const deleteButton = ref<HTMLButtonElement | null>(null)
const toolbar = ref<HTMLButtonElement | null>(null)
let drawerFocus: 'script' | 'delete' | null = null
let manageOpener: HTMLButtonElement | undefined
let importOpener: HTMLButtonElement | undefined
let deletedNeighbor: string | null | undefined
function focusDrawer() {
  if (drawerFocus === 'script') scriptButton.value?.focus({ preventScroll: true })
  if (drawerFocus === 'delete') deleteButton.value?.focus({ preventScroll: true })
  drawerFocus = null
}
function restoreDrawerFocus() {
  if (!drawer.value && manageOpener?.isConnected)
    manageOpener.focus({ preventScroll: true })
}
function restoreEditorFocus() {
  if (editor.value) return
  if (editorSource.value) {
    drawerFocus = 'script'
    drawerCovered.value = false
  } else {
    (importOpener?.isConnected ? importOpener : toolbar.value)?.focus()
  }
}

const managed = computed(() => sources.value.find((s) => s.id === managedId.value))
const invalidInterval = computed(() =>
  managed.value?.role === 'publisher' &&
  (interval.value === null || !Number.isInteger(interval.value) || interval.value < 0),
)
const fieldNames = { name: 'sources.name', interval: 'sources.interval', enabled: 'sources.enabled' }
const groups = computed(() => [
  { role: 'publisher', title: t('sources.index'), entries: sources.value.filter((s) => s.role === 'publisher') },
  { role: 'fallback_indexer', title: t('sources.fallback'), entries: sources.value.filter((s) => s.role === 'fallback_indexer') },
])
function manage(source: SourceSummary, event: MouseEvent) {
  manageOpener = event.currentTarget as HTMLButtonElement
  managedId.value = source.id
  name.value = source.name
  interval.value = source.interval_hours
  enabled.value = source.enabled
  settingError.value = undefined
  partialSave.value = false
  drawer.value = true
}
function script(source: SourceSummary | null, event: MouseEvent) {
  if (source) drawerCovered.value = true
  else importOpener = event.currentTarget as HTMLButtonElement
  editorSource.value = source
  editor.value = true
}
function askDelete(target: string) {
  deleteError.value = ''
  deleteTarget.value = target
  drawerCovered.value = true
  deleting.value = true
}
async function saveSettings() {
  const hours = interval.value
  if (settingBusy.value || !managed.value || invalidInterval.value) return
  const source = managed.value
  const base = `/sources/${encodeURIComponent(source.id)}`
  settingBusy.value = true
  settingError.value = undefined
  partialSave.value = false
  const changes = []
  if (name.value !== source.name) changes.push(['name', { name: name.value }] as const)
  if (source.role === 'publisher' && hours !== source.interval_hours)
    changes.push(['interval', { interval_hours: hours }] as const)
  if (enabled.value !== source.enabled) changes.push(['enabled', { enabled: enabled.value }] as const)
  try {
    for (const [field, body] of changes) {
      try {
        const refreshed = await mutate(`${base}/${field}`, 'PUT', body)
        if (!refreshed && managed.value) Object.assign(managed.value, body)
        partialSave.value = true
      } catch (e) {
        settingError.value = () => t('sources.fieldNotSaved', { field: t(fieldNames[field]), error: errorText(e) })
        return
      }
    }
    drawer.value = false
  } finally {
    settingBusy.value = false
  }
}
async function remove() {
  if (!managedId.value || settingBusy.value) return
  const id = managedId.value
  const rows = groups.value.flatMap((group) => group.entries)
  const index = rows.findIndex((source) => source.id === id)
  const neighborId = rows[index + 1]?.id ?? rows[index - 1]?.id
  settingBusy.value = true
  deleteError.value = ''
  try {
    const refreshed = await mutate(`/sources/${encodeURIComponent(id)}`, 'DELETE')
    if (!refreshed) sources.value = sources.value.filter((source) => source.id !== id)
    clear(id)
    deletedNeighbor = neighborId ?? null
    deleting.value = false
    drawer.value = false
  } catch (e) {
    deleteError.value = errorText(e)
    void nextTick(() => confirmDelete.value?.focus({ preventScroll: true }))
  } finally {
    settingBusy.value = false
  }
}
function focusAfterDelete() {
  if (deleting.value) return
  if (drawer.value) drawerFocus = 'delete'
  drawerCovered.value = false
  if (deletedNeighbor === undefined) return
  const buttons = document.querySelectorAll<HTMLButtonElement>('[data-manage-id]')
  const neighbor = Array.from(buttons).find((button) => button.dataset.manageId === deletedNeighbor)
  const target = neighbor ?? toolbar.value
  target?.focus()
  deletedNeighbor = undefined
}
function stateClass(source: SourceSummary) {
  const state = feedback[source.id]
  if (state) return state.detail ? 'warn' : state.busy ? 'info' : 'good'
  return sourceWarning(source.status) ? 'warn' : source.checked_at ? 'good' : ''
}
function rowAction(source: SourceSummary) {
  const action = feedback[source.id]?.action
  if (action && action !== 'update') return t(action === 'cancel' ? 'shared.cancel' : 'sources.recheck')
  return sourceWarning(source.status) ? t('sources.recheck') : t('sources.update')
}
</script>
<template>
  <section class="sources">
    <div class="sources-toolbar">
      <button ref="toolbar" class="btn" :disabled="loading" @click="refreshList">
        <RemoteIcon name="refresh" />{{ t('shared.refresh') }}
      </button>
      <button class="btn" :disabled="updatingAll" @click="updateAll">{{ updatingAll ? t('sources.startingUpdates') : t('sources.updateAll') }}</button>
      <button v-if="sources.length" class="btn primary" @click="script(null, $event)">
        <RemoteIcon name="plus" />{{ t('sources.importScript') }}
      </button>
    </div>
    <div
      v-if="notice && !loading && !listError"
      class="status notice"
      :class="notice.warning ? 'warn' : 'good'"
      role="status"
    >
      <RemoteIcon :name="notice.warning ? 'alert' : 'check'" />
      <div>
        <strong>{{ notice.title }}</strong>
        <p v-if="notice.detail">{{ notice.detail }}</p>
      </div>
    </div>
    <div v-if="loading" class="source-table" :aria-label="t('sources.loading')" aria-busy="true">
      <div v-for="n in 3" :key="n" class="source-row">
        <div v-for="column in 3" :key="column" class="source-sk"></div>
      </div>
    </div>
    <div v-else-if="listError" class="box empty-wall" role="alert" :title="listError">
      <RemoteIcon name="alert" />
      <h3>{{ t('sources.loadFailed') }}</h3>
      <p>{{ t('sources.loadFailedHelp') }}</p>
      <button class="btn" @click="refreshList">{{ t('sources.reload') }}</button>
    </div>
    <div v-else-if="!sources.length" class="box empty-wall">
      <RemoteIcon name="list" />
      <h3>{{ t('sources.noSources') }}</h3>
      <p>{{ t('sources.noSourcesHelp') }}</p>
      <button class="btn primary" @click="script(null, $event)">
        <RemoteIcon name="plus" />{{ t('sources.importScript') }}
      </button>
    </div>
    <div v-else class="source-groups">
      <section v-for="group in groups" :key="group.role" class="source-group">
        <h3>{{ group.title }}</h3>
        <div class="source-table">
          <div class="source-row header" aria-hidden="true">
            <span>{{ t('sources.source') }}</span><span>{{ t('sources.enabled') }}</span><span>{{ t('sources.latestStatus') }}</span><span>{{ t('sources.actions') }}</span>
          </div>
          <div v-if="!group.entries.length" class="group-empty muted small">{{ t('sources.emptyGroup', { group: group.title }) }}</div>
          <div v-for="source in group.entries" :key="source.id" class="source-row">
            <div class="source-name">
              <strong>{{ source.name }}</strong>
              <small>
                {{ source.origin === 'builtin' ? t('sources.builtin') : t('sources.custom') }} ·
                {{ source.role === 'publisher' ? t('sources.publisher') : t('sources.fallback') }}
              </small>
            </div>
            <span class="status-text">
              <span class="dot" :class="{ off: !source.enabled }"></span>
              {{ source.enabled ? t('sources.active') : t('sources.inactive') }}
            </span>
            <div class="status-text state" :class="stateClass(source)" role="status">
              <span>{{ feedback[source.id]?.label || sourceWarning(source.status) || lastCheck(source.checked_at) }}</span>
              <small v-if="feedback[source.id]?.detail">{{ feedback[source.id]?.detail }}</small>
            </div>
            <div class="source-actions">
              <button
                v-if="source.role === 'publisher'"
                class="btn compact"
                :disabled="feedback[source.id]?.locked"
                :aria-label="t('sources.actionNamed', { action: rowAction(source), name: source.name })"
                @click="act(source.id)"
              >
                {{ rowAction(source) }}
              </button>
              <button class="btn compact ghost" :data-manage-id="source.id" :aria-label="t('sources.manageNamed', { name: source.name })" @click="manage(source, $event)">{{ t('sources.manage') }}</button>
            </div>
          </div>
        </div>
      </section>
    </div>
    <NDrawer
      :show="drawer && !drawerCovered"
      display-directive="show"
      width="var(--source-drawer-width)"
      placement="right"
      class="source-drawer"
      aria-labelledby="source-drawer-title"
      :mask-closable="!settingBusy"
      :close-on-esc="!settingBusy"
      @update:show="drawer = $event"
      @after-enter="focusDrawer"
      @after-leave="restoreDrawerFocus"
    >
      <section v-if="managed" class="drawer-panel">
        <div class="panel-head top">
          <div>
            <h3 id="source-drawer-title">{{ managed.name }}</h3>
            <p class="muted small">
              {{ managed.origin === 'builtin' ? t('sources.builtin') : t('sources.custom') }} ·
              {{ managed.role === 'publisher' ? t('sources.index') : t('sources.fallback') }}
            </p>
          </div>
          <button
            class="btn icon-btn ghost"
            :aria-label="t('sources.closeManage')"
            :disabled="settingBusy"
            @click="drawer = false"
          >
            <RemoteIcon name="close" />
          </button>
        </div>
        <div class="stack">
          <div class="box small muted source-info">
            <p>{{ t('sources.pageHosts', { hosts: domainList.format(managed.page_hosts) || t('sources.none') }) }}</p>
            <p>{{ t('sources.downloadHosts', { hosts: domainList.format(managed.download_hosts) || t('sources.none') }) }}</p>
            <p>{{ t('sources.entries', { count: managed.entry_count }) }}</p>
          </div>
          <label class="switch-row">
            {{ t('sources.enableSource') }}
            <input v-model="enabled" class="switch" type="checkbox" role="switch" :disabled="settingBusy" />
          </label>
          <label class="label">
            {{ t('sources.name') }}
            <input v-model="name" class="field" type="text" :disabled="settingBusy" />
          </label>
          <div v-if="managed.role === 'publisher'" class="interval-field">
            <label class="label" for="source-interval">{{ t('sources.intervalHours') }}</label>
            <input
              id="source-interval"
              v-model.number="interval"
              class="field"
              type="number"
              min="0"
              step="1"
              :disabled="settingBusy"
              :aria-invalid="invalidInterval"
              :aria-describedby="invalidInterval ? 'source-interval-error' : 'source-interval-hint'"
            />
            <span v-if="invalidInterval" id="source-interval-error" class="small field-error" role="alert">{{ t('sources.invalidInterval') }}</span>
            <span v-else id="source-interval-hint" class="small muted">{{ t('sources.intervalHint') }}</span>
          </div>
          <div v-if="settingError" class="status bad" role="alert">
            <RemoteIcon name="alert" />
            <div>
              <strong>{{ partialSave ? t('sources.partialSave') : t('sources.saveFailed') }}</strong>
              <p>{{ settingError() }}</p>
              <p>{{ t('sources.formKept') }}</p>
            </div>
          </div>
          <button
            class="btn primary block"
            :disabled="settingBusy || invalidInterval"
            @click="saveSettings"
          >
            {{ settingBusy ? t('sources.saving') : t('sources.saveSettings') }}
          </button>
        </div>
        <div class="stack">
          <div class="action-row">
            <button v-if="managed.script" ref="scriptButton" class="btn" :disabled="settingBusy" @click="script(managed, $event)">
              <RemoteIcon name="code" />{{ managed.origin === 'builtin' ? t('sources.viewScript') : t('sources.editScript') }}
            </button>
            <button
              v-if="managed.origin !== 'builtin'"
              ref="deleteButton"
              class="btn ghost"
              :disabled="settingBusy"
              @click="askDelete(managed.name)"
            >
              {{ t('sources.deleteSource') }}
            </button>
          </div>
        </div>
      </section>
    </NDrawer>
    <NModal v-model:show="deleting" :mask-closable="!settingBusy" :close-on-esc="!settingBusy" @after-enter="cancelDelete?.focus()" @after-leave="focusAfterDelete">
      <div class="confirm box overlay-panel stack" role="alertdialog" aria-modal="true" aria-labelledby="delete-title" aria-describedby="delete-detail">
        <div class="panel-head top">
          <h3 id="delete-title">{{ t('sources.confirmDelete', { name: deleteTarget }) }}</h3>
          <button class="btn icon-btn ghost" tabindex="0" :aria-label="t('sources.closeDelete')" :disabled="settingBusy" @click="deleting = false">
            <RemoteIcon name="close" />
          </button>
        </div>
        <p id="delete-detail" class="muted">{{ t('sources.deleteHelp') }}</p>
        <div v-if="deleteError" class="status bad" role="alert">
          <RemoteIcon name="alert" /><div><strong>{{ t('sources.deleteFailed') }}</strong><p>{{ deleteError }}</p></div>
        </div>
        <div class="action-row right">
          <button ref="cancelDelete" class="btn" tabindex="0" :disabled="settingBusy" @click="deleting = false">{{ t('shared.cancel') }}</button>
          <button ref="confirmDelete" class="btn danger" tabindex="0" :disabled="settingBusy" @click="remove">
            {{ settingBusy ? t('sources.deleting') : t('sources.deleteSource') }}
          </button>
        </div>
      </div>
    </NModal>
    <ScriptEditor v-model:show="editor" :source="editorSource" :api="api" @saved="saved" @after-leave="restoreEditorFocus" />
  </section>
</template>
<style scoped>
.sources-toolbar {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 22px;
}
.sources-toolbar .primary {
  margin-inline-start: auto;
}
.notice {
  margin-bottom: 15px;
}
.source-groups {
  display: grid;
  gap: 20px;
}
.source-group h3 {
  font-size: 16px;
  margin: 0 0 8px;
}
.source-table {
  border: 1px solid var(--line);
  border-radius: 11px;
  background: #171c27;
  overflow: hidden;
}
.source-row {
  display: grid;
  grid-template-columns: minmax(135px,1fr) minmax(106px,.65fr) minmax(130px,1fr) auto;
  align-items: center;
  gap: 10px;
  padding: 10px 13px;
  min-height: 66px;
}
.source-row + .source-row {
  border-top: 1px solid #2a3243;
}
.source-row.header {
  font-size: 12px;
  color: var(--muted);
  background: #212736;
  min-height: 38px;
  padding-block: 7px;
}
.source-name {
  min-width: 0;
  overflow-wrap: anywhere;
}
.source-name strong,.source-name small {
  display: block;
}
.source-name small {
  color: var(--muted);
  font-size: 12px;
}
.status-text {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  font-size: 13px;
  overflow-wrap: anywhere;
}
.status-text.warn {
  color: var(--warn);
}
.status-text.good {
  color: var(--success);
}
.status-text.info {
  color: #d6c8ff;
}
.state {
  display: block;
}
.state small {
  display: block;
}
.source-actions {
  display: flex;
  justify-content: flex-end;
  gap: 5px;
  flex-wrap: wrap;
}
.source-actions .btn {
  min-height: 39px;
  padding-inline: 9px;
  font-size: 13px;
}
.source-row .dot {
  width: 6px;
  height: 6px;
}
.source-sk {
  height: 15px;
  width: 70%;
  border-radius: 6px;
  background: #293344;
}
.group-empty {
  padding: 14px;
}
:global(.source-drawer.n-drawer) {
  --source-drawer-width: min(100%, 390px);
}
.source-info {
  padding: 13px;
  overflow-wrap: anywhere;
}
.label .field {
  width: 100%;
}
.interval-field {
  display: grid;
  gap: 5px;
}
.field-error {
  color: var(--danger);
}
.field[type="number"] {
  appearance: textfield;
}
.field::-webkit-inner-spin-button {
  appearance: none;
}
.switch-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 8px;
}
.switch {
  appearance: none;
  border: 1px solid #8f79ce;
  background: #4a3973;
  border-radius: 20px;
  width: 45px;
  height: 26px;
  position: relative;
  cursor: pointer;
  margin: 8px 0;
}
.switch::before {
  content: '';
  position: absolute;
  left: 3px;
  top: 3px;
  width: 18px;
  height: 18px;
  border-radius: 50%;
  background: var(--primary);
  transform: translateX(18px);
}
.switch:not(:checked) {
  background: #30394b;
  border-color: #586680;
}
.switch:not(:checked)::before {
  background: #b6bfd2;
  transform: none;
}
.confirm {
  width: min(370px,calc(100vw - 36px));
  max-height: calc(100dvh - 18px);
}
.confirm h3,.confirm p {
  margin: 0;
}
@media(max-width:790px) {
  .source-row {
    grid-template-columns: minmax(120px,1fr) minmax(90px,auto);
    gap: 6px 10px;
  }
  .source-row.header {
    display: none;
  }
  .source-actions {
    grid-column: 2;
    grid-row: 1/span 2;
    align-self: center;
  }
  .source-row .status-text {
    grid-column: 1;
  }
  .source-actions .btn {
    min-height: 44px;
  }
}
@media (max-width: 460px) {
  :global(.source-drawer.n-drawer) {
    --source-drawer-width: 100%;
    border-radius: 10px 0 0 10px;
  }
  .source-actions {
    max-width: 110px;
  }
  .source-row {
    padding-inline: 10px;
  }
  .sources-toolbar .primary {
    margin-inline-start: 0;
  }
  .confirm {
    width: min(370px,calc(100vw - 18px));
  }
}
</style>
