<script setup lang="ts">
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useId,
  watch,
} from 'vue'
import { darkTheme, NConfigProvider, NDrawer } from 'naive-ui'
import type { SourceSummary } from '../../../packages/contracts/generated/protocol'
import { createRemoteApi, errorText, HttpError } from './remote-api'
import type { RemoteApi } from './remote-api'
import { themeOverrides } from './theme'
import InstallView from './install/InstallView.vue'
import SourcesView from './sources/SourcesView.vue'
import RemoteIcon from './RemoteIcon.vue'
import logo from './logo.webp?inline'

type Page = 'install' | 'sources'
const page = ref<Page>('install')
const menuOpen = ref(false)
const menuVisible = ref(false)
const menuTarget = ref<HTMLElement | null>(null)
const menuButton = ref<HTMLElement | null>(null)
const mainViewport = ref<HTMLElement | null>(null)
const scrollPositions: Record<Page, number> = { install: 0, sources: 0 }
const menuId = useId()
const compactScreen = window.matchMedia('(max-width: 790px)')
const narrow = ref(compactScreen.matches)

const accessKey = ref('')
const keyInput = ref<HTMLInputElement | null>(null)
const connecting = ref(false)
const loginError = ref('')
const keyError = ref(false)
const session = shallowRef<{ api: RemoteApi; sources: SourceSummary[] }>()
let pendingConnection: RemoteApi | undefined

const menuItems = [
  { page: 'install', icon: 'grid', label: '安装补丁' },
  { page: 'sources', icon: 'list', label: '订阅源' },
] as const
const pageTitle = computed(() =>
  page.value === 'install' ? '安装补丁' : '订阅源',
)
const pageDetail = computed(() =>
  page.value === 'install'
    ? '从宿主的 Steam 游戏库选择安装目标。'
    : '管理宿主的索引源和补查源。',
)
const address = window.location.host

async function connect(): Promise<void> {
  if (connecting.value || !accessKey.value.trim()) return
  keyError.value = false
  loginError.value = ''
  connecting.value = true
  const api = createRemoteApi(accessKey.value.trim(), () => {
    if (session.value?.api !== api) return
    session.value = undefined
    menuOpen.value = false
    menuVisible.value = false
    api.dispose()
    keyError.value = true
    loginError.value = '访问密钥已失效，请重新连接。'
  })
  pendingConnection = api
  try {
    const { sources } = await api.request<{ sources: SourceSummary[] }>(
      '/sources',
    )
    page.value = 'install'
    scrollPositions.install = 0
    scrollPositions.sources = 0
    session.value = { api, sources }
    accessKey.value = ''
  } catch (error) {
    api.dispose()
    keyError.value = error instanceof HttpError && error.status === 401
    loginError.value = keyError.value
      ? '密钥不正确，请核对宿主显示的数字。'
      : errorText(error)
  } finally {
    pendingConnection = undefined
    connecting.value = false
  }
}

function pickPage(value: Page): void {
  if (value !== page.value) {
    scrollPositions[page.value] = mainViewport.value?.scrollTop ?? 0
    page.value = value
    void nextTick(() => mainViewport.value?.scrollTo(0, scrollPositions[value]))
  }
  menuOpen.value = false
}

function updateWidth(event: MediaQueryListEvent): void {
  narrow.value = event.matches
  if (!narrow.value) menuOpen.value = false
}

function openMenu(): void {
  menuVisible.value = true
  menuOpen.value = true
}

function restoreMenuFocus(): void {
  if (menuOpen.value) return
  menuVisible.value = false
  if (narrow.value)
    void nextTick(() => menuButton.value?.focus({ preventScroll: true }))
}

watch(keyError, (invalid) => {
  if (invalid) keyInput.value?.focus()
}, { flush: 'post' })
onMounted(() => compactScreen.addEventListener('change', updateWidth))
onUnmounted(() => {
  compactScreen.removeEventListener('change', updateWidth)
  pendingConnection?.dispose()
  session.value?.api.dispose()
})
</script>

<template>
  <NConfigProvider :theme="darkTheme" :theme-overrides="themeOverrides">
    <main v-if="!session" class="remote-login">
      <div class="remote-brand login-brand">
        <img :src="logo" width="32" height="32" alt="" />
        <div>PatchHub <small>Remote</small></div>
      </div>
      <form class="login-card stack" aria-labelledby="login-title" @submit.prevent="connect">
        <header>
          <h1 id="login-title">连接到宿主</h1>
          <p class="small">输入 PatchHub 上显示的访问密钥。</p>
        </header>
        <div class="remote-address login-address">
          <span class="dot" aria-hidden="true"></span>{{ address }}
        </div>
        <div>
          <label class="label" for="remote-key">访问密钥</label>
          <input
            id="remote-key"
            ref="keyInput"
            v-model="accessKey"
            class="field"
            type="password"
            inputmode="numeric"
            autocomplete="current-password"
            placeholder="输入 6 位密钥"
            :aria-invalid="keyError"
            :aria-describedby="keyError ? 'login-key-error' : undefined"
            :disabled="connecting"
            required
          />
          <p v-if="keyError" id="login-key-error" class="error-text" role="alert">
            {{ loginError }}
          </p>
        </div>
        <div v-if="loginError && !keyError" class="status bad" role="alert" :title="loginError">
          <RemoteIcon name="alert" />
          <div>
            <strong>连接不到宿主</strong>
            <p>检查宿主上的 Remote 是否开启，然后重试。</p>
          </div>
        </div>
        <button class="btn primary block" type="submit" :disabled="connecting">
          <RemoteIcon v-if="connecting" class="spin" name="refresh" />
          {{ connecting ? '正在连接' : loginError && !keyError ? '重新连接' : '连接' }}
        </button>
      </form>
    </main>

    <div v-else class="remote-workspace">
      <aside v-show="!narrow" class="remote-sidebar">
        <div class="remote-brand">
          <img :src="logo" width="32" height="32" alt="" />
          <div>PatchHub <small>Remote</small></div>
        </div>
        <Teleport :to="menuTarget ?? 'body'" :disabled="!narrow || !menuTarget">
          <nav class="remote-nav" aria-label="一级菜单">
            <button
              v-for="item in menuItems"
              :key="item.page"
              type="button"
              class="remote-nav-item"
              :aria-current="page === item.page ? 'page' : undefined"
              @click="pickPage(item.page)"
            >
              <RemoteIcon :name="item.icon" />
              {{ item.label }}
            </button>
          </nav>
        </Teleport>
        <div class="remote-address sidebar-address">
          <span class="dot" aria-hidden="true"></span>{{ address }}
        </div>
      </aside>
      <main ref="mainViewport" class="remote-main">
        <header class="remote-page-header">
          <button
            v-if="narrow"
            ref="menuButton"
            type="button"
            class="btn icon-btn remote-menu-button"
            aria-label="打开一级菜单"
            :aria-expanded="menuOpen"
            :aria-controls="menuId"
            @click="openMenu"
          >
            <RemoteIcon name="menu" />
          </button>
          <div>
            <h1>{{ pageTitle }}</h1>
            <p>{{ pageDetail }}</p>
          </div>
        </header>
        <InstallView
          v-show="page === 'install'"
          :api="session.api"
          :active="page === 'install'"
          :menu-visible="menuVisible"
        />
        <SourcesView
          v-show="page === 'sources'"
          :api="session.api"
          :initial-sources="session.sources"
        />
      </main>
      <NDrawer
        v-model:show="menuOpen"
        placement="left"
        width="min(82%, 260px)"
        display-directive="show"
        class="remote-menu-drawer"
        aria-label="左侧一级菜单"
        @after-leave="restoreMenuFocus"
      >
        <div class="remote-menu-panel">
          <div class="panel-head">
            <div class="remote-brand">
              <img :src="logo" width="32" height="32" alt="" />
              <div>PatchHub <small>Remote</small></div>
            </div>
            <button
              type="button"
              tabindex="0"
              class="btn ghost icon-btn"
              aria-label="关闭菜单"
              @click="menuOpen = false"
            >
              <RemoteIcon name="close" />
            </button>
          </div>
          <div :id="menuId" ref="menuTarget"></div>
        </div>
      </NDrawer>
    </div>
  </NConfigProvider>
</template>
