<script setup lang="ts">
import { applyHostLocale, useI18n } from './i18n'
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef, useId, watch } from 'vue'
import { darkTheme, NConfigProvider, NDrawer } from 'naive-ui'
import type { SourceSummary } from '../../../packages/contracts/generated/protocol'
import { createRemoteApi, errorText, HttpError, type RemoteApi } from './remote-api'
import { themeOverrides } from './theme'
import InstallView from './install/InstallView.vue'
import SourcesView from './sources/SourcesView.vue'
import RemoteIcon from './RemoteIcon.vue'
import logo from './logo.webp?inline'

const { preference, setLanguage, t, naiveLocale, naiveDateLocale } = useI18n()
const language = computed({ get: () => preference.value, set: setLanguage })
const languageOptions = computed(() => [
  { value: 'auto', label: t('app.auto') },
  { value: 'zh-CN', label: t('app.simplifiedChinese') },
  { value: 'zh-TW', label: t('app.traditionalChinese') },
  { value: 'en', label: t('app.english') },
  { value: 'ja', label: t('app.japanese') },
] as const)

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
const loginFailure = ref<(() => string)>()
const loginError = computed(() => loginFailure.value?.() ?? '')
const keyError = ref(false)
const session = shallowRef<{ api: RemoteApi; sources: SourceSummary[] }>()
let pendingConnection: RemoteApi | undefined

const menuItems = computed(() => [
  {
    page: 'install',
    icon: 'grid',
    label: t('app.install'),
    detail: t('app.installDetail'),
  },
  {
    page: 'sources',
    icon: 'list',
    label: t('app.sources'),
    detail: t('app.sourcesDetail'),
  },
] as const)
const currentPage = computed(() => menuItems.value[page.value === 'install' ? 0 : 1])
const address = window.location.host

async function connect(): Promise<void> {
  if (connecting.value || !accessKey.value.trim()) return
  keyError.value = false
  loginFailure.value = undefined
  connecting.value = true
  const api = createRemoteApi(accessKey.value.trim(), () => {
    if (session.value?.api !== api) return
    session.value = undefined
    menuOpen.value = false
    menuVisible.value = false
    api.dispose()
    keyError.value = true
    loginFailure.value = () => t('app.keyExpired')
  })
  pendingConnection = api
  try {
    const { sources, locale } = await api.request<{ sources: SourceSummary[]; locale?: string }>('/sources')
    applyHostLocale(locale)
    page.value = 'install'
    scrollPositions.install = 0
    scrollPositions.sources = 0
    session.value = { api, sources }
    accessKey.value = ''
  } catch (error) {
    api.dispose()
    keyError.value = error instanceof HttpError && error.status === 401
    loginFailure.value = keyError.value
      ? () => t('app.wrongKey')
      : () => errorText(error)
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
  <NConfigProvider :theme="darkTheme" :theme-overrides="themeOverrides" :locale="naiveLocale" :date-locale="naiveDateLocale">
    <main v-if="!session" class="remote-login">
      <div class="remote-brand login-brand">
        <img :src="logo" width="32" height="32" alt="" />
        <div>PatchHub <small>Remote</small></div>
      </div>
      <form class="login-card stack" aria-labelledby="login-title" @submit.prevent="connect">
        <header>
          <h1 id="login-title">{{ t('app.connectTitle') }}</h1>
          <p class="small">{{ t('app.connectDetail') }}</p>
        </header>
        <div class="remote-address login-address">
          <span class="dot" aria-hidden="true"></span>{{ address }}
        </div>
        <div>
          <label class="label" for="remote-key">{{ t('app.accessKey') }}</label>
          <input
            id="remote-key"
            ref="keyInput"
            v-model="accessKey"
            class="field"
            type="password"
            inputmode="numeric"
            autocomplete="current-password"
            :placeholder="t('app.keyPlaceholder')"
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
            <strong>{{ t('app.connectionFailed') }}</strong>
            <p>{{ t('app.connectionHelp') }}</p>
          </div>
        </div>
        <button class="btn primary block" type="submit" :disabled="connecting">
          <RemoteIcon v-if="connecting" class="spin" name="refresh" />
          {{ connecting ? t('app.connecting') : loginError && !keyError ? t('app.reconnect') : t('app.connect') }}
        </button>
        <select v-model="language" class="field" :aria-label="t('app.language')">
          <option v-for="option in languageOptions" :key="option.value" :value="option.value">
            {{ option.label }}
          </option>
        </select>
      </form>
    </main>

    <div v-else class="remote-workspace">
      <aside v-show="!narrow" class="remote-sidebar">
        <div class="remote-brand">
          <img :src="logo" width="32" height="32" alt="" />
          <div>PatchHub <small>Remote</small></div>
        </div>
        <Teleport :to="menuTarget ?? 'body'" :disabled="!narrow || !menuTarget">
          <nav class="remote-nav" :aria-label="t('app.menu')">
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
            <select v-model="language" class="field" :aria-label="t('app.language')">
              <option v-for="option in languageOptions" :key="option.value" :value="option.value">
                {{ option.label }}
              </option>
            </select>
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
            :aria-label="t('app.openMenu')"
            :aria-expanded="menuOpen"
            :aria-controls="menuId"
            @click="openMenu"
          >
            <RemoteIcon name="menu" />
          </button>
          <div>
            <h1>{{ currentPage.label }}</h1>
            <p>{{ currentPage.detail }}</p>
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
        :aria-label="t('app.sideMenu')"
        @after-leave="restoreMenuFocus"
      >
        <div class="drawer-panel remote-menu-panel">
          <div class="panel-head top">
            <div class="remote-brand">
              <img :src="logo" width="32" height="32" alt="" />
              <div>PatchHub <small>Remote</small></div>
            </div>
            <button
              type="button"
              tabindex="0"
              class="btn ghost icon-btn"
              :aria-label="t('app.closeMenu')"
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
