import { computed, readonly, ref } from 'vue'
import { dateEnUS, dateJaJP, dateZhCN, dateZhTW, enUS, jaJP, zhCN, zhTW } from 'naive-ui'
import { getLocale, normalizeLocale, setLocale, subscribeLocale } from '../../../packages/ui/src/i18n'
import { SUPPORTED_LOCALES, t as translate, type LocalePreference } from '../../../packages/ui/src/index'

const storageKey = 'patchhub.remote.locale'
const stored = localStorage.getItem(storageKey)
let saved: LocalePreference | undefined = stored === 'auto'
  ? stored
  : SUPPORTED_LOCALES.find((value) => value === stored)
const preference = ref<LocalePreference>(saved ?? 'auto')
const locale = ref(getLocale())
const locales = { 'zh-CN': zhCN, 'zh-TW': zhTW, en: enUS, ja: jaJP }
const dateLocales = { 'zh-CN': dateZhCN, 'zh-TW': dateZhTW, en: dateEnUS, ja: dateJaJP }

function syncLocale() {
  locale.value = getLocale()
  document.documentElement.lang = locale.value
}
subscribeLocale(syncLocale)
setLocale(preference.value, navigator.language)
syncLocale()

export function applyHostLocale(hostLocale?: string | null) {
  if (saved === undefined && hostLocale && hostLocale !== 'auto') {
    preference.value = normalizeLocale(hostLocale)
    setLocale(preference.value)
  }
}

function setLanguage(value: LocalePreference) {
  localStorage.setItem(storageKey, value)
  saved = value
  preference.value = value
  setLocale(value, navigator.language)
}

export function t(key: string, params?: Record<string, string | number>) {
  void locale.value
  return translate(`web.${key}`, params)
}

const naiveLocale = computed(() => locales[locale.value])
const naiveDateLocale = computed(() => dateLocales[locale.value])

export function useI18n() {
  return { locale: readonly(locale), preference: readonly(preference), setLanguage, t, naiveLocale, naiveDateLocale }
}
