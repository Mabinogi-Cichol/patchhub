<script setup lang="ts">
import {
  computed,
  h,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useId,
} from 'vue'
import {
  darkTheme,
  NAlert,
  NButton,
  NConfigProvider,
  NDrawer,
  NDrawerContent,
  NForm,
  NFormItem,
  NInput,
  NLayout,
  NLayoutSider,
  NMenu,
} from 'naive-ui'
import type { MenuOption } from 'naive-ui'
import type { SourceSummary } from '../../../packages/contracts/generated/protocol'
import { createRemoteApi, errorText, HttpError } from './remote-api'
import type { RemoteApi } from './remote-api'
import { themeOverrides } from './theme'
import InstallView from './install/InstallView.vue'
import SourcesView from './sources/SourcesView.vue'
import logo from './logo.webp?inline'

type Page = 'install' | 'sources'
const page = ref<Page>('install')
const menuOpen = ref(false)
const menuVisible = ref(false)
const menuTarget = ref<HTMLElement | null>(null)
const menuButton = ref<HTMLElement | null>(null)
const menuId = useId()
const compactScreen = window.matchMedia('(max-width: 879px)')
const narrow = ref(compactScreen.matches)

const accessKey = ref('')
const connecting = ref(false)
const loginError = ref('')
const keyError = ref(false)
const session = shallowRef<{ api: RemoteApi; sources: SourceSummary[] }>()
let pendingConnection: RemoteApi | undefined

const menuOptions: MenuOption[] = [
  {
    label: '安装补丁',
    key: 'install',
    icon: () =>
      h('span', {
        class: 'remote-menu-icon install-icon',
        'aria-hidden': 'true',
      }),
  },
  {
    label: '订阅源',
    key: 'sources',
    icon: () =>
      h('span', {
        class: 'remote-menu-icon source-icon',
        'aria-hidden': 'true',
      }),
  },
]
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
  if (connecting.value) return
  keyError.value = false
  loginError.value = ''
  connecting.value = true
  const api = createRemoteApi(accessKey.value.trim(), () => {
    if (session.value?.api !== api) return
    session.value = undefined
    menuOpen.value = false
    menuVisible.value = false
    api.dispose()
    loginError.value = '访问密钥已失效，请重新连接。'
  })
  pendingConnection = api
  try {
    const { sources } = await api.request<{ sources: SourceSummary[] }>(
      '/sources',
    )
    page.value = 'install'
    session.value = { api, sources }
    accessKey.value = ''
  } catch (error) {
    api.dispose()
    keyError.value = error instanceof HttpError && error.status === 401
    loginError.value = keyError.value
      ? '密钥不正确，请核对宿主显示的数字。'
      : `连接失败：${errorText(error)}`
  } finally {
    pendingConnection = undefined
    connecting.value = false
  }
}

function pickPage(value: Page): void {
  page.value = value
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
    void nextTick(() => menuButton.value?.focus())
}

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
        <img :src="logo" width="32" height="32" alt="" /><span
          >PatchHub <small>Remote</small></span
        >
      </div>
      <section class="login-panel" aria-labelledby="login-title">
        <header>
          <h1 id="login-title">连接到宿主</h1>
          <p>输入 PatchHub 上显示的访问密钥。</p>
        </header>
        <div class="remote-address">{{ address }}</div>
        <NForm @submit.prevent="connect">
          <NFormItem
            label="访问密钥"
            :validation-status="keyError ? 'error' : undefined"
            :feedback="keyError ? loginError : undefined"
          >
            <NInput
              v-model:value="accessKey"
              type="password"
              placeholder="输入 6 位密钥"
              :input-props="{
                inputmode: 'numeric',
                autocomplete: 'current-password',
                'aria-label': '访问密钥',
                'aria-invalid': keyError,
                'aria-describedby': keyError ? 'login-key-error' : undefined,
              }"
              :disabled="connecting"
            />
            <template v-if="keyError" #feedback
              ><span id="login-key-error" role="alert">{{
                loginError
              }}</span></template
            >
          </NFormItem>
          <NAlert
            v-if="loginError && !keyError"
            type="error"
            class="login-error"
            role="alert"
            >{{ loginError }}</NAlert
          >
          <NButton
            type="primary"
            attr-type="submit"
            block
            :loading="connecting"
            :disabled="!accessKey.trim()"
          >
            {{ connecting ? '正在连接' : '连接' }}
          </NButton>
        </NForm>
      </section>
    </main>

    <NLayout v-else class="remote-workspace" :has-sider="!narrow">
      <NLayoutSider
        v-show="!narrow"
        bordered
        :width="200"
        class="remote-sidebar"
      >
        <div class="remote-brand">
          <img :src="logo" width="32" height="32" alt="" /><span
            >PatchHub <small>Remote</small></span
          >
        </div>
        <Teleport :to="menuTarget ?? 'body'" :disabled="!narrow || !menuTarget">
          <nav aria-label="一级菜单">
            <NMenu
              :value="page"
              :options="menuOptions"
              :indent="16"
              @update:value="pickPage"
            />
          </nav>
        </Teleport>
        <div class="remote-address sidebar-address">{{ address }}</div>
      </NLayoutSider>
      <main class="remote-main">
        <header class="remote-page-header">
          <button
            v-if="narrow"
            ref="menuButton"
            type="button"
            class="remote-menu-button"
            aria-label="打开一级菜单"
            :aria-expanded="menuOpen"
            :aria-controls="menuId"
            @click="openMenu"
          >
            <span aria-hidden="true"></span>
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
        :width="264"
        display-directive="show"
        @after-leave="restoreMenuFocus"
      >
        <NDrawerContent title="PatchHub Remote" closable>
          <div :id="menuId" ref="menuTarget"></div>
        </NDrawerContent>
      </NDrawer>
    </NLayout>
  </NConfigProvider>
</template>
