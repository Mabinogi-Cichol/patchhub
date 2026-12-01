<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, useId, watch } from 'vue'
import { NDrawer, NDrawerContent } from 'naive-ui'
import RemoteIcon from '../RemoteIcon.vue'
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
      :class="{ 'with-task-entry': showTaskEntry }"
      aria-label="已安装 Steam 游戏"
      :aria-busy="loading"
    >
      <div class="toolbar">
        <label class="search">
          <RemoteIcon name="search" />
          <input
            v-model="query"
            class="field"
            placeholder="搜索游戏名或 AppID"
            aria-label="搜索游戏名或 AppID"
          />
        </label>
        <button class="btn" type="button" :disabled="loading" @click="refresh">
          <RemoteIcon name="refresh" />刷新
        </button>
      </div>
      <div v-if="gamesError" class="box empty-wall" role="alert" :title="gamesError">
        <RemoteIcon name="alert" />
        <h3>无法读取游戏</h3>
        <p>请确认宿主上的 Steam 库可用。</p>
        <button class="btn" @click="refresh">重新读取</button>
      </div>
      <div v-else-if="!loading && !matches.length" class="box empty-wall">
        <RemoteIcon :name="games.length ? 'search' : 'grid'" />
        <h3>{{ games.length ? `找不到「${query}」` : '宿主上没有已安装游戏' }}</h3>
        <p>{{ games.length ? '可尝试其他名称或 AppID。' : '在宿主 Steam 安装游戏后刷新列表。' }}</p>
        <button v-if="games.length" class="btn" @click="query = ''">清除搜索</button>
        <button v-else class="btn" @click="refresh">刷新游戏</button>
      </div>
      <template v-else>
        <p v-if="!loading || games.length" class="count" role="status">
          {{ matches.length }} 个{{ query.trim() ? '匹配的' : '已安装' }}实例
        </p>
        <div class="wall-grid">
          <template v-if="loading && !games.length">
            <div v-for="slot in 4" :key="slot">
              <div class="skeleton"></div>
              <div class="skeleton-line"></div>
            </div>
          </template>
          <button
            v-for="game in matches"
            :key="game.game_id"
            class="game"
            :aria-pressed="highlighted === game.game_id"
            :data-game-id="game.game_id"
            :disabled="busy"
            @click="select(game, $event)"
          >
            <span class="cover" :data-poster-appid="game.appid">
              <img
                v-if="posters[game.appid]"
                :key="posters[game.appid]"
                :src="posters[game.appid]"
                alt=""
                loading="lazy"
                @error="($event.target as HTMLImageElement).hidden = true"
              />
              <span class="poster-missing" aria-hidden="true">
                <RemoteIcon name="image" />
                <strong>{{ game.name }}</strong>
                <small>无海报</small>
              </span>
              <span
                v-if="highlighted === game.game_id"
                class="selected-tag"
                aria-hidden="true"
              >
                <RemoteIcon name="check" />已选
              </span>
            </span>
            <span class="game-info">
              <strong>{{ game.name }}</strong>
              <small>AppID {{ game.appid }}<template v-if="game.library"> · {{ game.library }}</template></small>
            </span>
          </button>
        </div>
      </template>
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
        header-style="padding: 12px 16px"
        body-content-style="padding: 16px 16px max(20px, env(safe-area-inset-bottom))"
      >
        <template #header>
          <div class="drawer-head">
            <h3 :id="titleId" ref="drawerTitle" tabindex="-1">
              {{ status ? '安装状态' : '安装到所选游戏' }}
            </h3>
            <button
              class="btn icon-btn ghost"
              aria-label="收起安装面板"
              @click="drawer = false"
            >
              <RemoteIcon name="close" />
            </button>
          </div>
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
      class="btn task-entry"
      @click="openDrawer(taskEntry)"
    >
      <span>{{ selected.name }} · {{ status.label }}</span>
      <RemoteIcon name="arrow" />
    </button>
  </div>
</template>
<style scoped>
.library {
  min-width: 0;
}
.library.with-task-entry {
  padding-bottom: 52px;
  scroll-padding-bottom: 86px;
}
.toolbar {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
  margin-bottom: 14px;
}
.search {
  flex: 1;
  min-width: 135px;
  position: relative;
}
.search :deep(.icon) {
  position: absolute;
  inset-inline-start: 13px;
  top: 13px;
  color: var(--muted);
  pointer-events: none;
}
.search input {
  padding-inline-start: 38px;
  width: 100%;
}
.count {
  font-size: 12px;
  color: var(--muted);
  margin: 0 0 12px;
}
.wall-grid {
  display: grid;
  grid-template-columns: repeat(4,minmax(0,1fr));
  gap: 15px;
}
.game {
  min-width: 0;
  display: block;
  text-align: left;
  color: var(--text);
  padding: 0;
  border: 1px solid var(--line);
  background: #171c28;
  border-radius: 10px;
  overflow: hidden;
  transition: border-color 120ms ease,background-color 120ms ease;
}
.game:hover:not(:disabled) {
  border-color: #7e70aa;
}
.game[aria-pressed="true"] {
  border-color: var(--primary);
  box-shadow: 0 0 0 1px var(--primary);
  background: #28223a;
}
.cover {
  position: relative;
  display: block;
  aspect-ratio: 2/3;
  overflow: hidden;
  background: #232b3a;
}
.cover img {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  z-index: 1;
}
.poster-missing {
  height: 100%;
  display: grid;
  place-content: center;
  text-align: center;
  padding: 8px;
  color: #e0e5f5;
  background: radial-gradient(ellipse at 20% 15%,#373651,#232a3a 75%);
}
.poster-missing :deep(.icon) {
  margin: 0 auto 8px;
  width: 25px;
  height: 25px;
}
.poster-missing strong {
  font-size: 14px;
}
.poster-missing small {
  font-size: 11px;
  color: var(--muted);
  margin-top: 4px;
}
.selected-tag {
  position: absolute;
  z-index: 2;
  top: 8px;
  right: 8px;
  display: flex;
  gap: 4px;
  align-items: center;
  background: var(--primary);
  color: var(--on-primary);
  border-radius: 6px;
  padding: 3px 6px;
  font-size: 12px;
  font-weight: 750;
}
.game-info {
  display: block;
  min-height: 74px;
  padding: 8px 9px;
}
.game-info strong,.game-info small {
  display: block;
  overflow-wrap: anywhere;
}
.game-info strong {
  font-size: 13px;
  line-height: 1.35;
}
.game-info small {
  color: var(--muted);
  font-size: 11px;
  line-height: 1.4;
  margin-top: 4px;
}
.skeleton {
  border-radius: 8px;
  background: #242c3a;
  aspect-ratio: 2/3;
}
.skeleton-line {
  margin: 10px 0 0;
  height: 12px;
  width: 72%;
  border-radius: 6px;
  background: #252d3d;
}
.drawer-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 7px;
  width: 100%;
}
.drawer-head h3 {
  font-size: 18px;
  letter-spacing: -.02em;
  line-height: 1.5;
}
.task-entry {
  position: fixed;
  z-index: 10;
  bottom: max(13px,env(safe-area-inset-bottom));
  right: 16px;
  justify-content: space-between;
  max-width: min(calc(100% - 32px),390px);
  background: #2b2442;
  border-color: #6a599c;
  box-shadow: 0 8px 24px #090a11bb;
  text-align: left;
}
.task-entry span {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.task-entry :deep(.icon) {
  flex: none;
}
:global(.install-drawer .n-drawer-header) {
  border-bottom: 1px solid var(--line);
}
:global(.install-drawer.n-drawer) {
  border: 1px solid var(--line);
}
:global(.install-drawer .n-drawer-header__main) {
  width: 100%;
}
:global(.install-drawer .n-drawer-content) {
  background: var(--surface);
}
@media (min-width:1300px) {
  .wall-grid {
    grid-template-columns: repeat(5,minmax(0,1fr));
  }
}
@media (max-width:1050px) {
  .wall-grid {
    grid-template-columns: repeat(3,minmax(0,1fr));
  }
}
@media (max-width:790px) {
  .library.with-task-entry {
    padding-bottom: 0;
  }
  .wall-grid {
    gap: 12px;
  }
  .task-entry {
    left: 16px;
    max-width: none;
  }
}
@media (max-width:460px) {
  .wall-grid {
    grid-template-columns: repeat(2,minmax(0,1fr));
  }
  .game-info {
    min-height: 65px;
  }
}
</style>
