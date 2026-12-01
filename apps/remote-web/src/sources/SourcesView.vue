<script setup lang="ts">
import { computed, ref } from 'vue'
import {
  NButton,
  NDrawer,
  NDrawerContent,
  NFlex,
  NInput,
  NInputNumber,
  NModal,
  NSwitch,
} from 'naive-ui'
import type { SourceSummary } from '../../../../packages/contracts/generated/protocol'
import { errorText, type RemoteApi } from '../remote-api'
import ScriptEditor from './ScriptEditor.vue'
import { lastCheck, sourceWarning, useSources } from './useSources'
const props = defineProps<{ api: RemoteApi; initialSources: SourceSummary[] }>()
const {
  sources,
  feedback,
  notice,
  noticeError,
  loading,
  message,
  refreshList,
  mutate,
  act,
  updateAll,
  saved,
  clear,
} = useSources(props.api, props.initialSources)
const managedId = ref<string | null>(null),
  drawer = ref(false),
  editor = ref(false),
  deleting = ref(false),
  settingBusy = ref(false)
const editorSource = ref<SourceSummary | null>(null),
  name = ref(''),
  interval = ref<number | null>(0),
  enabled = ref(false),
  settingError = ref('')
const managed = computed(() =>
  sources.value.find((s) => s.id === managedId.value),
)
const groups = computed(() => [
  {
    role: 'publisher',
    title: '索引源',
    entries: sources.value.filter((s) => s.role === 'publisher'),
  },
  {
    role: 'fallback_indexer',
    title: '补查源',
    entries: sources.value.filter((s) => s.role === 'fallback_indexer'),
  },
])
function manage(source: SourceSummary) {
  managedId.value = source.id
  name.value = source.name
  interval.value = source.interval_hours
  enabled.value = source.enabled
  settingError.value = ''
  drawer.value = true
}
function script(source: SourceSummary | null) {
  editorSource.value = source
  editor.value = true
}
async function changeSetting(suffix: string, body: object) {
  if (!managedId.value) return
  settingBusy.value = true
  settingError.value = ''
  try {
    await mutate(
      `/sources/${encodeURIComponent(managedId.value)}/${suffix}`,
      'PUT',
      body,
    )
  } catch (e) {
    settingError.value = errorText(e)
    if (suffix === 'enabled') enabled.value = !enabled.value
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
</script>
<template>
  <section class="sources">
    <NFlex class="toolbar" :size="8"
      ><NButton :loading="loading" @click="refreshList">刷新</NButton
      ><NButton @click="updateAll">更新全部</NButton
      ><NButton class="import-action" type="primary" @click="script(null)"
        >导入脚本</NButton
      ></NFlex
    >
    <p v-if="notice" :class="['notice', { error: noticeError }]" role="status">
      {{ notice }}
    </p>
    <div v-for="group in groups" :key="group.role" class="group">
      <h2>
        {{ group.title }} <span>{{ group.entries.length }}</span>
      </h2>
      <p v-if="!group.entries.length" class="empty">暂无{{ group.title }}</p>
      <div v-else class="source-list">
        <div class="source-row row-header" aria-hidden="true">
          <span>来源</span><span>最近状态</span><span>操作</span>
        </div>
        <article
          v-for="source in group.entries"
          :key="source.id"
          class="source-row"
        >
          <div class="identity">
            <strong>{{ source.name }}</strong
            ><span class="badge" :class="{ enabled: source.enabled }">{{
              source.enabled ? '已启用' : '已停用'
            }}</span
            ><small
              >{{ source.origin === 'builtin' ? '内置' : '自定义' }} ·
              {{ source.entry_count }} 条</small
            >
          </div>
          <div class="state" role="status">
            <span>{{
              feedback[source.id]?.label ||
              sourceWarning(source.status) ||
              lastCheck(source.checked_at)
            }}</span
            ><small v-if="feedback[source.id]?.detail" class="error">{{
              feedback[source.id]?.detail
            }}</small>
          </div>
          <div class="row-actions">
            <NButton
              v-if="source.role === 'publisher'"
              :disabled="feedback[source.id]?.locked"
              :aria-label="`${feedback[source.id]?.action || '更新'}：${source.name}`"
              @click="act(source.id)"
              >{{ feedback[source.id]?.action || '更新' }}</NButton
            ><NButton quaternary @click="manage(source)">管理</NButton>
          </div>
        </article>
      </div>
    </div>
    <NDrawer
      v-model:show="drawer"
      :width="440"
      placement="right"
      class="source-drawer"
      ><NDrawerContent :title="managed?.name || '来源设置'" closable>
        <template v-if="managed"
          ><div class="settings">
            <p>
              {{ managed.origin === 'builtin' ? '内置来源' : '自定义来源' }} ·
              {{ managed.status }} · {{ managed.entry_count }} 条
            </p>
            <p>
              页面域名：{{ managed.page_hosts.join('、') || '无'
              }}<br />下载域名：{{ managed.download_hosts.join('、') || '无'
              }}<br />{{ lastCheck(managed.checked_at) }}
            </p>
            <label class="switch"
              >启用来源
              <NSwitch
                v-model:value="enabled"
                :disabled="settingBusy"
                @update:value="
                  (value) => changeSetting('enabled', { enabled: value })
                "
            /></label>
            <label>名称<NInput v-model:value="name" /></label
            ><NButton
              :disabled="settingBusy"
              @click="changeSetting('name', { name })"
              >保存名称</NButton
            >
            <template v-if="managed.role === 'publisher'"
              ><label
                >自动更新间隔（小时，0 为关闭）<NInputNumber
                  v-model:value="interval"
                  :min="0"
                  :precision="0" /></label
              ><NButton
                :disabled="settingBusy || interval === null"
                @click="changeSetting('interval', { interval_hours: interval })"
                >保存间隔</NButton
              ></template
            >
            <p v-if="settingError" class="error" role="alert">
              {{ settingError }}
            </p>
            <div class="buttons">
              <NButton v-if="managed.script" @click="script(managed)">{{
                managed.origin === 'builtin' ? '查看脚本' : '编辑脚本'
              }}</NButton
              ><NButton
                v-if="managed.origin !== 'builtin'"
                type="error"
                secondary
                @click="deleting = true"
                >删除来源</NButton
              >
            </div>
          </div></template
        >
      </NDrawerContent></NDrawer
    >
    <NModal
      v-model:show="deleting"
      preset="dialog"
      title="删除来源"
      :content="`确定删除来源“${managed?.name}”？`"
      positive-text="删除"
      negative-text="取消"
      :loading="settingBusy"
      @positive-click="remove"
    />
    <ScriptEditor
      v-model:show="editor"
      :source="editorSource"
      :api="api"
      @saved="saved"
    />
  </section>
</template>
<style scoped>
.sources {
  color: var(--remote-text);
}
.toolbar {
  margin-bottom: 22px;
}
.import-action {
  margin-inline-start: auto;
}
.group {
  margin-bottom: 20px;
}
h2 {
  margin-bottom: 8px;
  font-size: 16px;
}
h2 span,
p,
small {
  color: var(--remote-muted);
}
h2 span,
small {
  font-size: 12px;
}
.source-list {
  border: 1px solid var(--remote-line);
  border-radius: 11px;
  background: #171c27;
}
.source-row {
  display: grid;
  grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr) 170px;
  align-items: center;
  gap: 12px;
  padding: 10px 13px;
}
.source-row + .source-row {
  border-top: 1px solid var(--remote-line);
}
.row-header {
  border-radius: 11px 11px 0 0;
  background: #212736;
  color: var(--remote-muted);
  font-size: 12px;
}
.row-header > :last-child {
  text-align: right;
}
.buttons,
.row-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.row-actions {
  justify-content: flex-end;
}
.identity,
.state {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 8px;
  min-width: 0;
  overflow-wrap: anywhere;
}
small {
  display: block;
  width: 100%;
}
.badge {
  border-radius: 6px;
  background: var(--remote-control);
  color: var(--remote-muted);
  padding: 2px 6px;
  font-size: 12px;
}
.badge.enabled {
  color: var(--remote-success);
}
.notice,
.empty {
  padding: 14px;
  background: var(--remote-surface);
  border: 1px solid var(--remote-line);
  border-radius: 8px;
  margin-bottom: 16px;
}
.error {
  color: var(--remote-error);
  overflow-wrap: anywhere;
}
.settings {
  display: grid;
  gap: 12px;
}
.settings label {
  display: grid;
  gap: 8px;
}
.settings .switch {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.settings p {
  line-height: 1.7;
  overflow-wrap: anywhere;
}
.source-drawer {
  max-width: 100vw;
}
@media (max-width: 650px) {
  .import-action {
    margin-inline-start: 0;
  }
  .row-header {
    display: none;
  }
  .source-row {
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 4px 8px;
  }
  .state {
    grid-column: 1;
  }
  .row-actions {
    grid-column: 2;
    grid-row: 1 / span 2;
  }
}
</style>
