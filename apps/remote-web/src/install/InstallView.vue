<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, useId, watch } from 'vue'
import {
  NButton,
  NDrawer,
  NDrawerContent,
  NFlex,
  NGrid,
  NGridItem,
  NInput,
  NSkeleton,
} from 'naive-ui'
import type { RemoteApi } from '../remote-api'
import PatchPanel from './PatchPanel.vue'
import { useInstallation, type RemoteGame } from './useInstallation'
const props = defineProps<{
  api: RemoteApi
  active: boolean
  menuVisible: boolean
}>()
const query = ref('')
const drawer = ref(false)
const library = ref<HTMLElement>()
const drawerTitle = ref<HTMLElement>()
const taskEntry = ref<HTMLButtonElement>()
const titleId = useId()
let opener: HTMLElement | undefined
let returningToLibrary = false
const state = useInstallation(props.api, () => {
  if (props.active && !drawer.value) openDrawer()
})
const {
  games,
  posters,
  selected,
  file,
  loading,
  gamesError,
  busy,
  status,
  submittedFormat,
  taskInProgress,
} = state
const drawerShown = computed(
  () => props.active && !props.menuVisible && drawer.value && !!selected.value,
)
const highlighted = computed(
  () => (drawerShown.value ? selected.value?.game_id : undefined),
)
const showTaskEntry = computed(
  () =>
    props.active && !props.menuVisible && !drawer.value && taskInProgress.value,
)
const matches = computed(() => {
  const q = query.value.trim().toLocaleLowerCase()
  return games.value.filter((g) =>
    `${g.name} ${g.appid}`.toLocaleLowerCase().includes(q),
  )
})
let observer: IntersectionObserver | undefined,
  pending = new Set<number>(),
  batchTimer: number | undefined
function queue(id: number) {
  pending.add(id)
  window.clearTimeout(batchTimer)
  batchTimer = window.setTimeout(() => {
    const ids = [...pending]
    pending.clear()
    void state.loadPosters(ids)
  }, 50)
}
function observe() {
  observer?.disconnect()
  library.value
    ?.querySelectorAll<HTMLElement>('[data-poster-appid]')
    .forEach((el) => observer?.observe(el))
}
function openDrawer(trigger?: HTMLElement) {
  opener = trigger
  drawer.value = true
}
function select(game: RemoteGame, event: MouseEvent) {
  state.selectGame(game)
  openDrawer(event.currentTarget as HTMLButtonElement)
}
function focusDrawer() {
  if (drawerShown.value) drawerTitle.value?.focus({ preventScroll: true })
}
function returnToLibrary() {
  returningToLibrary = true
  drawer.value = false
}
function finishClosing() {
  if (returningToLibrary) {
    returningToLibrary = false
    file.value = undefined
    state.reviewFile()
  }
  restoreFocus()
}
const statusActions = {
  'cancel-upload': state.cancel,
  'cancel-install': state.cancel,
  'recheck-receipt': state.recheck,
  'recheck-task': state.recheck,
  'review-file': state.reviewFile,
  return: returnToLibrary,
}
function restoreFocus() {
  if (!props.active || props.menuVisible || drawer.value) return
  const card =
    selected.value &&
    library.value?.querySelector<HTMLButtonElement>(
      `[data-game-id="${CSS.escape(selected.value.game_id)}"]`,
    )
  const target = [
    opener,
    showTaskEntry.value ? taskEntry.value : undefined,
    card,
  ].find(
    (element) =>
      element?.getClientRects().length && !element.matches(':disabled'),
  )
  const focusTarget = target ?? library.value?.querySelector('input')
  focusTarget?.focus({ preventScroll: true })
  opener = undefined
}
function refresh() {
  void state.refreshGames().then(() => nextTick(observe))
}
watch(matches, () => void nextTick(observe))
watch([() => props.active, selected], ([active, game]) => {
  if (!active || !game) drawer.value = false
})
watch(showTaskEntry, (visible) => {
  if (!visible && taskEntry.value === document.activeElement)
    void nextTick(restoreFocus)
})
onMounted(() => {
  observer = new IntersectionObserver(
    (entries) =>
      entries.forEach((entry) => {
        if (entry.isIntersecting) {
          queue(Number((entry.target as HTMLElement).dataset.posterAppid))
          observer?.unobserve(entry.target)
        }
      }),
    { rootMargin: '300px' },
  )
  refresh()
  void state.restoreCurrent()
})
onUnmounted(() => {
  observer?.disconnect()
  window.clearTimeout(batchTimer)
})
</script>
<template>
  <div class="install-layout">
    <section
      ref="library"
      class="library"
      aria-label="已安装 Steam 游戏"
      :aria-busy="loading"
    >
      <NFlex class="toolbar" :size="8">
        <NInput
          v-model:value="query"
          placeholder="搜索游戏名或 AppID"
          clearable
          :input-props="{ 'aria-label': '搜索游戏名或 AppID' }"
        />
        <NButton :loading="loading" @click="refresh">刷新</NButton>
      </NFlex>
      <div v-if="gamesError" class="notice empty-library" role="alert">
        <strong>无法读取游戏</strong>
        <p>请确认宿主上的 Steam 库可用。{{ gamesError }}</p>
        <NButton @click="refresh">重新读取</NButton>
      </div>
      <div v-else-if="!loading && !matches.length" class="notice empty-library">
        <strong>{{
          games.length ? '没有匹配的游戏' : '宿主上没有已安装游戏'
        }}</strong>
        <p>
          {{
            games.length
              ? '可尝试其他名称或 AppID。'
              : '在宿主 Steam 安装游戏后刷新列表。'
          }}
        </p>
        <NButton v-if="games.length" @click="query = ''">清除搜索</NButton>
        <NButton v-else @click="refresh">刷新游戏</NButton>
      </div>
      <p
        v-if="!gamesError && !loading && matches.length"
        class="game-count"
        role="status"
      >
        {{ matches.length }} 个安装实例
      </p>
      <NGrid
        v-if="!gamesError"
        cols="2 500:3 650:4 860:5"
        responsive="self"
        :x-gap="14"
        :y-gap="16"
      >
        <template v-if="loading && !games.length">
          <NGridItem v-for="slot in 4" :key="slot"
            ><NSkeleton class="poster" animated
          /></NGridItem>
        </template>
        <NGridItem v-for="game in matches" :key="game.game_id">
          <button
            class="game"
            :class="{ active: highlighted === game.game_id }"
            :aria-pressed="highlighted === game.game_id"
            :data-game-id="game.game_id"
            :disabled="busy"
            @click="select(game, $event)"
          >
            <div class="poster" :data-poster-appid="game.appid">
              <img
                v-if="posters[game.appid]"
                :key="posters[game.appid]"
                :src="posters[game.appid]"
                alt=""
                loading="lazy"
                @error="
                  ($event.target as HTMLImageElement).style.display = 'none'
                "
              />
              <span class="placeholder" aria-hidden="true">{{
                game.name
              }}</span>
              <span
                v-if="highlighted === game.game_id"
                class="badge"
                aria-hidden="true"
                >✓ 已选</span
              >
            </div>
            <div class="game-info">
              <strong>{{ game.name }}</strong>
              <small>AppID {{ game.appid }}</small>
              <small v-if="game.library" class="library-name">{{
                game.library
              }}</small>
            </div>
          </button>
        </NGridItem>
      </NGrid>
    </section>
    <NDrawer
      :show="drawerShown"
      display-directive="show"
      placement="right"
      width="min(400px, 100%)"
      class="install-drawer"
      :aria-labelledby="titleId"
      @update:show="drawer = $event"
      @after-enter="focusDrawer"
      @after-leave="finishClosing"
    >
      <NDrawerContent
        closable
        header-style="padding: max(8px, env(safe-area-inset-top)) max(12px, env(safe-area-inset-right)) 8px max(16px, env(safe-area-inset-left))"
        body-content-style="padding: 16px max(16px, env(safe-area-inset-right)) max(20px, env(safe-area-inset-bottom)) max(16px, env(safe-area-inset-left))"
      >
        <template #header>
          <span :id="titleId" ref="drawerTitle" tabindex="-1">{{
            status ? '安装状态' : '安装到所选游戏'
          }}</span>
        </template>
        <PatchPanel
          v-if="selected"
          :game="selected"
          :poster="posters[selected.appid]"
          :file="file"
          :submitted-format="submittedFormat"
          :status="status"
          @file="file = $event"
          @submit="state.submit"
          @action="statusActions[$event]()"
        />
      </NDrawerContent>
    </NDrawer>
    <button
      v-if="showTaskEntry && selected && status"
      ref="taskEntry"
      type="button"
      class="task-entry"
      @click="openDrawer(taskEntry)"
    >
      <span>{{ selected.name }}</span>
      <strong>{{ status.label }} <span aria-hidden="true">→</span></strong>
    </button>
  </div>
</template>
<style scoped>
.library {
  padding-bottom: 80px;
}
.toolbar {
  align-items: center;
  margin-bottom: 14px;
}
.toolbar .n-input {
  flex: 1;
  min-width: 130px;
}
.game-count {
  margin-bottom: 12px;
  color: var(--remote-muted);
  font-size: 12px;
}
.game {
  display: block;
  width: 100%;
  padding: 0;
  border: 1px solid var(--remote-line);
  border-radius: 10px;
  overflow: hidden;
  text-align: left;
  color: var(--remote-text);
  background: #171c28;
  transition:
    border-color 120ms ease,
    background-color 120ms ease;
  cursor: pointer;
}
.game:hover:not(:disabled) {
  border-color: #7e70aa;
}
.game:focus-visible {
  outline: 2px solid var(--remote-focus);
  outline-offset: 3px;
}
.game.active {
  border-color: var(--remote-primary);
  box-shadow: 0 0 0 1px var(--remote-primary);
  background: #28223a;
}
.game:disabled {
  cursor: default;
}
.poster {
  position: relative;
  aspect-ratio: 2/3;
  display: grid;
  place-items: center;
  background: var(--remote-control);
  overflow: hidden;
}
.poster img {
  position: absolute;
  width: 100%;
  height: 100%;
  object-fit: cover;
  z-index: 1;
}
.placeholder {
  padding: 10px;
  text-align: center;
  font-size: 13px;
  color: var(--remote-muted);
  overflow-wrap: anywhere;
}
.badge {
  position: absolute;
  z-index: 2;
  top: 8px;
  right: 8px;
  background: var(--remote-primary);
  color: #21163e;
  border-radius: 6px;
  padding: 2px 7px;
  font-size: 12px;
  font-weight: 700;
}
.game-info {
  min-height: 67px;
  padding: 8px 9px;
}
.game strong,
.game small {
  display: block;
  overflow-wrap: anywhere;
  line-height: 1.4;
}
.game strong {
  font-size: 13px;
}
.game small {
  margin-top: 4px;
  color: var(--remote-muted);
  font-size: 12px;
}
:global(.install-drawer .n-drawer-header__close) {
  width: 44px;
  height: 44px;
}
.notice {
  color: var(--remote-muted);
}
.empty-library {
  padding: 35px 16px;
  border: 1px solid var(--remote-line);
  border-radius: 12px;
  text-align: center;
}
.empty-library strong {
  color: var(--remote-text);
}
.empty-library p {
  margin: 4px 0 12px;
}
.task-entry {
  position: fixed;
  z-index: 10;
  bottom: max(12px, env(safe-area-inset-bottom));
  right: 16px;
  max-width: min(400px, calc(100% - 32px));
  min-height: 44px;
  padding: 8px 14px;
  border: 1px solid #6a599c;
  border-radius: 8px;
  background: #2b2442;
  color: var(--remote-text);
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 10px;
  text-align: left;
}
.task-entry > span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.task-entry strong {
  color: var(--remote-primary);
  text-align: right;
}
@media (max-width: 879px) {
  .task-entry {
    left: 16px;
    max-width: none;
  }
}
</style>
