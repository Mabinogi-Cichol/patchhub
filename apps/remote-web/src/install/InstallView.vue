<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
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
const props = defineProps<{ api: RemoteApi; narrow: boolean }>()
const state = useInstallation(props.api)
const { games, posters, selected, file, loading, gamesError, busy, status } =
  state
const query = ref(''),
  drawer = ref(false),
  desktopTarget = ref<HTMLElement>(),
  mobileTarget = ref<HTMLElement>()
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
  document
    .querySelectorAll<HTMLElement>('[data-poster-appid]')
    .forEach((el) => observer?.observe(el))
}
function select(game: RemoteGame) {
  state.selectGame(game)
  if (props.narrow) drawer.value = true
}
function refresh() {
  void state.refreshGames().then(() => nextTick(observe))
}
watch(matches, () => void nextTick(observe))
watch(
  () => props.narrow,
  (narrow) => {
    if (narrow && selected.value) drawer.value = true
    if (!narrow) drawer.value = false
  },
)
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
    <section class="library" aria-label="已安装 Steam 游戏">
      <NFlex class="toolbar" :size="8">
        <NInput
          v-model:value="query"
          placeholder="搜索游戏名或 AppID"
          clearable
          :input-props="{ 'aria-label': '搜索游戏名或 AppID' }"
        />
        <NButton :loading="loading" @click="refresh">刷新</NButton>
      </NFlex>
      <p v-if="gamesError" class="notice" role="alert">
        读取游戏失败：{{ gamesError }}
      </p>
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
            :class="{ active: selected?.game_id === game.game_id }"
            :aria-pressed="selected?.game_id === game.game_id"
            :disabled="busy"
            @click="select(game)"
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
                v-if="selected?.game_id === game.game_id"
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
    <aside v-show="!narrow" ref="desktopTarget" class="desktop-panel"></aside>
    <NDrawer
      v-model:show="drawer"
      display-directive="show"
      placement="bottom"
      :height="'85%'"
      :trap-focus="true"
      ><NDrawerContent title="安装补丁" closable
        ><div ref="mobileTarget"></div></NDrawerContent
    ></NDrawer>
    <Teleport
      v-if="desktopTarget"
      :to="narrow && mobileTarget ? mobileTarget : desktopTarget"
      ><PatchPanel
        :game="selected"
        :poster="selected && posters[selected.appid]"
        :file="file"
        :busy="busy"
        :status="status"
        @file="file = $event"
        @submit="state.submit"
        @cancel="state.cancel"
        @recheck="state.recheck"
    /></Teleport>
    <button
      v-if="narrow && selected && !drawer"
      class="mobile-bar"
      @click="drawer = true"
    >
      <span>{{ selected.name }}</span
      ><strong>{{ status?.label || '继续安装' }} →</strong>
    </button>
  </div>
</template>
<style scoped>
.install-layout {
  display: flex;
  gap: 20px;
  align-items: flex-start;
}
.library {
  min-width: 0;
  flex: 1;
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
.desktop-panel {
  position: sticky;
  top: 24px;
  width: 292px;
  flex: none;
  border: 1px solid var(--remote-line);
  border-radius: 13px;
  background: var(--remote-surface);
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
.mobile-bar {
  position: fixed;
  z-index: 10;
  bottom: max(12px, env(safe-area-inset-bottom));
  left: 16px;
  right: 16px;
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
.mobile-bar span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mobile-bar strong {
  color: var(--remote-primary);
  white-space: nowrap;
}
</style>
