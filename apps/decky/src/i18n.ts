import { callable } from "@decky/api";
import { getLocale, getLocalePreference, normalizeLocale, setLocale, subscribeLocale, t, type LocalePreference } from "@patchhub/ui";
import { useSyncExternalStore } from "react";
import type { Settings } from "./cache";

export const getSettings = callable<[], Settings>("get_settings");
const saveLocale = callable<[LocalePreference], Settings>("set_locale");
let localeRevision = 0;

function applyLocale(preference: LocalePreference) {
  setLocale(preference, normalizeLocale(globalThis.navigator?.language));
}

export async function initLocale(preference?: LocalePreference) {
  const revision = localeRevision;
  const saved = preference ?? (await getSettings()).locale;
  if (revision === localeRevision) applyLocale(saved);
}

async function setLanguage(preference: LocalePreference) {
  const settings = await saveLocale(preference);
  // An older startup read may complete after a user saves their preference.
  localeRevision++;
  applyLocale(settings.locale);
}

export function useI18n() {
  const locale = useSyncExternalStore(subscribeLocale, getLocale, getLocale);
  const preference = useSyncExternalStore(subscribeLocale, getLocalePreference, getLocalePreference);
  return { locale, preference, t, setLanguage };
}
