<script setup lang="ts">
import { t } from '../i18n'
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
const searchInput = ref<HTMLInputElement>()
const drawerTitle = ref<HTMLElement>()
const taskEntry = ref<HTMLButtonElement>()
const titleId = useId()
let opener: HTMLElement | undefined
let returningToLibrary = false
const state = useInstallation(props.api, () => {
  if (props.active && (!drawer.value || !panelActivity.value)) openTask()
})
const {
  games,
  posters,
  selected,
  file,
  loading,
  gamesError,
  busy,
  activity,
  taskFile,
  submittedFormat,
} = state
const panelActivity = computed(() =>
  selected.value?.game_id === activity.value?.game.game_id ? activity.value : undefined,
)
const drawerShown = computed(
  () => props.active && !props.menuVisible && drawer.value && !!selected.value,
)
const highlighted = computed(
  () => (drawerShown.value ? selected.value?.game_id : undefined),
)
const showTaskEntry = computed(
  () =>
    props.active && !props.menuVisible && !drawer.value && !!activity.value,
)
const matches = computed(() => {
  const q = query.value.trim().toLocaleLowerCase()
  return games.value.filter((g) =>
    `${g.name} ${g.appid}`.toLocaleLowerCase().includes(q),
  )
})
const taskGameId = computed(() => activity.value?.game.game_id)
const taskInList = computed(() =>
  !gamesError.value && games.value.some((game) => game.game_id === taskGameId.value),
)
const taskInFilter = computed(() =>
  matches.value.some((game) => game.game_id === taskGameId.value),
)
const taskBadge = computed(() => {
  switch (activity.value?.stage) {
    case 'uploading': return t('install.uploadingBadge')
    case 'installing': return t('install.installingBadge')
    case 'recheck': return t('install.recheckBadge')
  }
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
  if (busy.value) return
  state.selectGame(game)
  openDrawer(event.currentTarget as HTMLButtonElement)
}
function openTask(trigger?: HTMLElement) {
  if (!activity.value) return
  state.selectGame(activity.value.game)
  openDrawer(trigger)
}
function findCard(gameId: string) {
  return library.value?.querySelector<HTMLButtonElement>(
    `[data-game-id="${CSS.escape(gameId)}"]`,
  )
}
async function locateGame(gameId: string, clearSearch: boolean) {
  if (clearSearch) query.value = ''
  await nextTick()
  const card = findCard(gameId)
  if (!card) return
  card.scrollIntoView({ block: 'center' })
  card.focus({ preventScroll: true })
}
async function clearSearch() {
  query.value = ''
  await nextTick()
  searchInput.value?.focus()
}
async function dismissTask() {
  const gameId = taskGameId.value
  if (selected.value?.game_id === gameId) file.value = undefined
  state.clearActivity()
  await nextTick()
  // The focused entry disappears. Return to the search when its card is offscreen.
  const card = gameId && findCard(gameId)
  const bounds = card ? card.getBoundingClientRect() : undefined
  if (card && bounds && bounds.top >= 0 && bounds.bottom <= window.innerHeight) {
    card.focus({ preventScroll: true })
  } else searchInput.value?.focus()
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
    state.clearActivity()
    file.value = undefined
  }
  void nextTick(restoreFocus)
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
    selected.value && findCard(selected.value.game_id)
  const target = [
    opener,
    showTaskEntry.value ? taskEntry.value : undefined,
    card,
  ].find(
    (element) =>
      element?.getClientRects().length && !element.matches(':disabled, [aria-disabled="true"]'),
  )
  if (target) target.focus({ preventScroll: true })
  else searchInput.value?.focus()
  opener = undefined
}
function refresh() {
  void state.refreshGames().then(() => nextTick(observe))
}
watch(matches, () => void nextTick(observe))
watch([() => props.active, selected], ([active, game]) => {
  if (!active || !game) drawer.value = false
})
watch(activity, (current) => {
  if (busy.value && drawer.value && !panelActivity.value && current?.status.action)
    openTask(opener)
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
      :aria-label="t('install.games')"
      :aria-busy="loading"
    >
      <div class="toolbar">
        <label class="search">
          <RemoteIcon name="search" />
          <input
            ref="searchInput"
            v-model="query"
            class="field"
            :placeholder="t('install.search')"
            :aria-label="t('install.search')"
          />
        </label>
        <button class="btn" type="button" :disabled="loading" @click="refresh">
          <RemoteIcon name="refresh" />{{ t('shared.refresh') }}
        </button>
      </div>
      <div v-if="gamesError" class="box empty-wall" role="alert" :title="gamesError">
        <RemoteIcon name="alert" />
        <h3>{{ t('install.gamesFailed') }}</h3>
        <p>{{ t('install.gamesFailedHelp') }}</p>
        <button class="btn" @click="refresh">{{ t('install.retryGames') }}</button>
      </div>
      <div v-else-if="!loading && !matches.length" class="box empty-wall">
        <RemoteIcon :name="games.length ? 'search' : 'grid'" />
        <h3>{{ games.length ? t('install.noMatch', { query }) : t('install.noGames') }}</h3>
        <p>{{ games.length ? t('install.searchHelp') : t('install.noGamesHelp') }}</p>
        <button v-if="games.length" class="btn" @click="clearSearch">{{ t('install.clearSearch') }}</button>
        <button v-else class="btn" @click="refresh">{{ t('install.refreshGames') }}</button>
      </div>
      <template v-else>
        <p v-if="!loading || games.length" class="count" role="status">
          {{ t(query.trim() ? 'install.matchCount' : 'install.installedCount', { count: matches.length }) }}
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
            :disabled="busy && taskGameId !== game.game_id"
            :aria-disabled="busy || undefined"
            :tabindex="busy ? -1 : undefined"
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
                <small>{{ t('install.noPoster') }}</small>
              </span>
              <span
                v-if="highlighted === game.game_id"
                class="selected-tag"
                aria-hidden="true"
              >
                <RemoteIcon name="check" />{{ t('install.selected') }}
              </span>
              <span v-if="taskBadge && taskGameId === game.game_id" class="task-tag">{{ taskBadge }}</span>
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
              {{ panelActivity ? t('install.status') : t('install.target') }}
            </h3>
            <button
              class="btn icon-btn ghost"
              :aria-label="t('install.collapse')"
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
          :file="panelActivity ? taskFile : file"
          :submitted-format="submittedFormat"
          :status="panelActivity?.status"
          :busy="busy"
          @file="file = $event"
          @submit="state.submit"
          @action="statusActions[$event]()"
        />
      </NDrawerContent>
    </NDrawer>
    <aside
      v-if="activity"
      class="task-entry"
      :class="{ 'task-entry-hidden': !showTaskEntry }"
      :aria-label="t('install.recentTask')"
    >
      <div role="status" class="task-summary">
        <strong :title="activity.game.name">{{ activity.game.name }}</strong>
        <small>AppID {{ activity.game.appid }}<template v-if="activity.game.library"> · {{ activity.game.library }}</template></small>
        <span>{{ activity.status.label }}</span>
        <small v-if="gamesError">{{ t('install.listUnavailable') }}</small>
        <small v-else-if="!loading && !taskInList">{{ t('install.taskNotInList') }}</small>
      </div>
      <div class="task-actions">
        <button ref="taskEntry" type="button" class="btn compact" @click="openTask(taskEntry)">
          {{ t('install.viewTask') }} <RemoteIcon name="arrow" />
        </button>
        <button
          v-if="taskInList"
          type="button"
          class="btn compact ghost"
          @click="locateGame(activity.game.game_id, !taskInFilter)"
        >
          {{ taskInFilter ? t('install.locateGame') : t('install.clearAndLocate') }}
        </button>
        <button
          v-if="activity.stage === 'finished'"
          type="button"
          class="btn ghost icon-btn"
          :aria-label="t('install.dismissTask')"
          @click="dismissTask"
        >
          <RemoteIcon name="close" />
        </button>
      </div>
    </aside>
  </div>
</template>
<style scoped>
.install-layout {
  display: flex;
  flex: 1;
  flex-direction: column;
}
.library {
  flex: 1;
  min-width: 0;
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
.game:hover:not([aria-disabled="true"]) {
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
.task-tag {
  position: absolute;
  z-index: 2;
  bottom: 8px;
  inset-inline-start: 8px;
  border-radius: 6px;
  background: #3b3059;
  color: #e3daff;
  padding: 2px 6px;
  font-size: 12px;
  font-weight: 650;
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
  position: sticky;
  transition-property: none;
  z-index: 10;
  bottom: max(13px,env(safe-area-inset-bottom));
  align-self: flex-end;
  width: min(100%, 390px);
  margin-top: calc(12px + max(13px, env(safe-area-inset-bottom)));
  padding: 10px;
  background: #2b2442;
  border: 1px solid #6a599c;
  border-radius: 10px;
  box-shadow: 0 8px 24px #090a11bb;
}
.task-entry-hidden {
  /* Keep the scroll range stable when a drawer covers the task entry. */
  visibility: hidden;
}
.task-summary {
  display: grid;
  gap: 2px;
  overflow-wrap: anywhere;
}
.task-summary strong {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.task-summary small {
  color: var(--muted);
}
.task-actions {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 6px;
}
.task-actions .btn {
  padding-inline: 8px;
}
.task-actions .icon-btn {
  margin-inline-start: auto;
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
  .wall-grid {
    gap: 12px;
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
