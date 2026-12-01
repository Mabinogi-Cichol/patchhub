<script setup lang="ts">
import { computed, ref } from 'vue'
import { NDrawer, NModal } from 'naive-ui'
import type { SourceSummary } from '../../../../packages/contracts/generated/protocol'
import { errorText, type RemoteApi } from '../remote-api'
import RemoteIcon from '../RemoteIcon.vue'
import ScriptEditor from './ScriptEditor.vue'
import { lastCheck, sourceWarning, useSources } from './useSources'

const props = defineProps<{ api: RemoteApi; initialSources: SourceSummary[] }>()
const { sources, feedback, notice, loading, listError, refreshList, mutate, act, updateAll, saved, clear } = useSources(props.api, props.initialSources)
const managedId = ref<string | null>(null)
const drawer = ref(false), editor = ref(false), deleting = ref(false), settingBusy = ref(false)
const editorSource = ref<SourceSummary | null>(null)
const name = ref(''), interval = ref<number | null>(0), enabled = ref(false), settingError = ref('')
const partialSave = ref(false)
const managed = computed(() => sources.value.find((s) => s.id === managedId.value))
const groups = computed(() => [
  { role: 'publisher', title: '索引源', entries: sources.value.filter((s) => s.role === 'publisher') },
  { role: 'fallback_indexer', title: '补查源', entries: sources.value.filter((s) => s.role === 'fallback_indexer') },
])
function manage(source: SourceSummary) {
  managedId.value = source.id
  name.value = source.name
  interval.value = source.interval_hours
  enabled.value = source.enabled
  settingError.value = ''
  partialSave.value = false
  drawer.value = true
}
function script(source: SourceSummary | null) {
  editorSource.value = source
  editor.value = true
}
async function saveSettings() {
  const hours = interval.value
  if (settingBusy.value || !managed.value || hours === null || !Number.isInteger(hours) || hours < 0) return
  const source = managed.value
  const base = `/sources/${encodeURIComponent(source.id)}`
  settingBusy.value = true
  settingError.value = ''
  partialSave.value = false
  const changes = []
  if (name.value !== source.name) changes.push(['name', { name: name.value }] as const)
  if (source.role === 'publisher' && hours !== source.interval_hours)
    changes.push(['interval', { interval_hours: hours }] as const)
  if (enabled.value !== source.enabled) changes.push(['enabled', { enabled: enabled.value }] as const)
  let savedCount = 0
  try {
    for (const [field, body] of changes) {
      await mutate(`${base}/${field}`, 'PUT', body)
      savedCount++
    }
    drawer.value = false
  } catch (e) {
    partialSave.value = savedCount > 0
    settingError.value = errorText(e)
  } finally {
    settingBusy.value = false
  }
}
async function remove() {
  if (!managedId.value) return
  const id = managedId.value
  settingBusy.value = true
  settingError.value = ''
  try {
    await mutate(`/sources/${encodeURIComponent(id)}`, 'DELETE')
    clear(id)
    deleting.value = false
    drawer.value = false
  } catch (e) {
    settingError.value = errorText(e)
    deleting.value = false
  } finally {
    settingBusy.value = false
  }
}
function stateClass(source: SourceSummary) {
  const state = feedback[source.id]
  if (state) return state.detail ? 'warn' : state.busy ? 'info' : 'good'
  return sourceWarning(source.status) ? 'warn' : source.checked_at ? 'good' : ''
}
function rowAction(source: SourceSummary) {
  const action = feedback[source.id]?.action
  if (action && action !== '更新') return action
  return sourceWarning(source.status) ? '重查' : '更新'
}
</script>
<template>
  <section class="sources">
    <div class="sources-toolbar">
      <button class="btn" :disabled="loading" @click="refreshList">
        <RemoteIcon name="refresh" />刷新
      </button>
      <button class="btn" @click="updateAll">更新全部</button>
      <button v-if="sources.length" class="btn primary" @click="script(null)">
        <RemoteIcon name="plus" />导入脚本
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
    <div v-if="loading" class="source-table" aria-label="正在读取来源" aria-busy="true">
      <div v-for="n in 3" :key="n" class="source-row">
        <div v-for="column in 3" :key="column" class="source-sk"></div>
      </div>
    </div>
    <div v-else-if="listError" class="box empty-wall" role="alert" :title="listError">
      <RemoteIcon name="alert" />
      <h3>无法读取来源</h3>
      <p>检查宿主连接后重新读取列表。</p>
      <button class="btn" @click="refreshList">重新读取</button>
    </div>
    <div v-else-if="!sources.length" class="box empty-wall">
      <RemoteIcon name="list" />
      <h3>还没有订阅源</h3>
      <p>导入 Lua 脚本添加一个来源。</p>
      <button class="btn primary" @click="script(null)">
        <RemoteIcon name="plus" />导入脚本
      </button>
    </div>
    <div v-else class="source-groups">
      <section v-for="group in groups" :key="group.role" class="source-group">
        <h3>{{ group.title }}</h3>
        <div class="source-table">
          <div class="source-row header" aria-hidden="true">
            <span>来源</span><span>启用状态</span><span>最近状态</span><span>操作</span>
          </div>
          <div v-if="!group.entries.length" class="group-empty muted small">暂无{{ group.title }}</div>
          <div v-for="source in group.entries" :key="source.id" class="source-row">
            <div class="source-name">
              <strong>{{ source.name }}</strong>
              <small>
                {{ source.origin === 'builtin' ? '内置' : '自定义' }} ·
                {{ source.role === 'publisher' ? '官方发布者' : '补查源' }}
              </small>
            </div>
            <span class="status-text">
              <span class="dot" :class="{ off: !source.enabled }"></span>
              {{ source.enabled ? '已启用' : '已停用' }}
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
                :aria-label="`${rowAction(source)}：${source.name}`"
                @click="act(source.id)"
              >
                {{ rowAction(source) }}
              </button>
              <button class="btn compact ghost" @click="manage(source)">管理</button>
            </div>
          </div>
        </div>
      </section>
    </div>
    <NDrawer
      :show="drawer && !editor && !deleting"
      width="var(--source-drawer-width)"
      placement="right"
      class="source-drawer"
      aria-labelledby="source-drawer-title"
      :mask-closable="!settingBusy"
      :close-on-esc="!settingBusy"
      @update:show="drawer = $event"
    >
      <section v-if="managed" class="source-panel">
        <div class="panel-head">
          <div>
            <h3 id="source-drawer-title">{{ managed.name }}</h3>
            <p class="muted small">
              {{ managed.origin === 'builtin' ? '内置' : '自定义' }} ·
              {{ managed.role === 'publisher' ? '索引源' : '补查源' }}
            </p>
          </div>
          <button
            class="btn icon-btn ghost"
            aria-label="关闭"
            :disabled="settingBusy"
            @click="drawer = false"
          >
            <RemoteIcon name="close" />
          </button>
        </div>
        <div class="stack">
          <div class="box small muted source-info">
            <p>页面域名　{{ managed.page_hosts.join('、') || '无' }}</p>
            <p>下载域名　{{ managed.download_hosts.join('、') || '无' }}</p>
            <p>索引条目　{{ managed.entry_count }}</p>
          </div>
          <label class="switch-row">
            启用来源
            <input v-model="enabled" class="switch" type="checkbox" role="switch" :disabled="settingBusy" />
          </label>
          <label class="label">
            来源名称
            <input v-model="name" class="field" type="text" :disabled="settingBusy" />
          </label>
          <label v-if="managed.role === 'publisher'" class="label">
            自动更新间隔（小时）
            <input v-model.number="interval" class="field" type="number" min="0" step="1" :disabled="settingBusy" />
            <span class="small muted">填 0 关闭自动更新</span>
          </label>
          <div v-if="settingError" class="status bad" role="alert">
            <RemoteIcon name="alert" />
            <div>
              <strong>{{ partialSave ? '部分设置已保存' : '设置未保存' }}</strong>
              <p>{{ settingError }}</p>
              <p>表单内容已保留。</p>
            </div>
          </div>
          <button
            class="btn primary block"
            :disabled="settingBusy || interval === null || !Number.isInteger(interval) || interval < 0"
            @click="saveSettings"
          >
            保存设置
          </button>
        </div>
        <div class="stack drawer-actions">
          <div class="action-row">
            <button v-if="managed.script" class="btn" :disabled="settingBusy" @click="script(managed)">
              <RemoteIcon name="code" />{{ managed.origin === 'builtin' ? '查看脚本' : '编辑脚本' }}
            </button>
            <button
              v-if="managed.origin !== 'builtin'"
              class="btn ghost"
              :disabled="settingBusy"
              @click="deleting = true"
            >
              删除来源
            </button>
          </div>
        </div>
      </section>
    </NDrawer>
    <NModal v-model:show="deleting" :mask-closable="!settingBusy" :close-on-esc="!settingBusy">
      <section class="confirm stack" role="alertdialog" aria-modal="true" aria-labelledby="delete-title" aria-describedby="delete-detail">
        <div class="panel-head">
          <h3 id="delete-title">删除「{{ managed?.name }}」？</h3>
          <button class="btn icon-btn ghost" aria-label="关闭" :disabled="settingBusy" @click="deleting = false">
            <RemoteIcon name="close" />
          </button>
        </div>
        <p id="delete-detail" class="muted">将从此宿主移除该来源及其设置。</p>
        <div class="action-row right">
          <button class="btn" :disabled="settingBusy" @click="deleting = false">取消</button>
          <button class="btn danger" :disabled="settingBusy" @click="remove">删除来源</button>
        </div>
      </section>
    </NModal>
    <ScriptEditor v-model:show="editor" :source="editorSource" :api="api" @saved="saved" />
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
  border: 1px solid var(--line);
  border-radius: 0;
  box-shadow: 0 16px 44px #08091299;
}
.source-panel {
  padding: 19px;
}
.source-panel .panel-head {
  align-items: flex-start;
}
.source-info {
  padding: 13px;
  overflow-wrap: anywhere;
}
.source-info p {
  margin: 0;
}
.label .field {
  width: 100%;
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
.drawer-actions {
  margin-top: 15px;
}
.confirm {
  background: var(--surface);
  border: 1px solid var(--line);
  border-radius: 13px;
  padding: 19px;
  width: min(370px,calc(100vw - 36px));
  max-height: calc(100dvh - 18px);
  overflow: auto;
  box-shadow: 0 16px 44px #08091299;
}
.confirm h3,.confirm p {
  margin: 0;
}
.confirm .panel-head {
  align-items: flex-start;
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
  .source-panel {
    padding: 13px;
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
    padding: 13px;
    width: min(370px,calc(100vw - 18px));
  }
}
</style>
