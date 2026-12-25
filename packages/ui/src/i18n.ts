import zhCN from "../../i18n/locales/zh-CN.json" with { type: "json" };
import zhTW from "../../i18n/locales/zh-TW.json" with { type: "json" };
import en from "../../i18n/locales/en.json" with { type: "json" };
import ja from "../../i18n/locales/ja.json" with { type: "json" };

export const SUPPORTED_LOCALES = ["zh-CN", "zh-TW", "en", "ja"] as const;
export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number];
export type LocalePreference = "auto" | SupportedLocale;

type Dictionary = { [key: string]: string | Dictionary };
const dictionaries: Record<SupportedLocale, Dictionary> = { "zh-CN": zhCN, "zh-TW": zhTW, en, ja };
const listeners = new Set<() => void>();
let preference: LocalePreference = "zh-CN";
let locale: SupportedLocale = "zh-CN";

export function normalizeLocale(value: string | null | undefined): SupportedLocale {
  const code = value?.trim().toLowerCase().replaceAll("_", "-");
  if (code === "schinese" || /^zh-(hans|cn|sg)(-|$)/.test(code ?? "")) return "zh-CN";
  if (code === "tchinese" || /^zh-(hant|tw|hk|mo)(-|$)/.test(code ?? "")) return "zh-TW";
  if (code === "japanese" || /^ja(-|$)/.test(code ?? "")) return "ja";
  return "en";
}

export function resolveLocale(value: LocalePreference, detectedLocale?: string | null): SupportedLocale {
  return value === "auto" ? normalizeLocale(detectedLocale ?? globalThis.navigator?.language) : value;
}

export function setLocale(value: LocalePreference, detectedLocale?: string | null): void {
  const resolved = resolveLocale(value, detectedLocale);
  if (value === preference && resolved === locale) return;
  preference = value;
  locale = resolved;
  for (const listener of listeners) listener();
}

export function getLocale(): SupportedLocale {
  return locale;
}

export function getLocalePreference(): LocalePreference {
  return preference;
}

export function subscribeLocale(listener: () => void): () => void {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function lookup(dictionary: Dictionary, path: string[]): string | undefined {
  let value: Dictionary | string = dictionary;
  for (const segment of path) {
    if (typeof value === "string" || !Object.hasOwn(value, segment)) return undefined;
    value = value[segment];
  }
  return typeof value === "string" ? value : undefined;
}

export function t(key: string, params?: Record<string, string | number>): string {
  const path = key.split(".");
  const template = lookup(dictionaries[locale], path) ?? lookup(en, path) ?? lookup(zhCN, path);
  if (template === undefined) return key;
  if (!params) return template;
  return template.replace(/\{([A-Za-z_][A-Za-z0-9_]*)\}/g, (match, name: string) =>
    Object.hasOwn(params, name) ? String(params[name]) : match);
}
