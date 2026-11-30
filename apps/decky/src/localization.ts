import { setUiLanguage, type UiLanguage } from "@patchhub/ui";

type SteamSettings = { GetCurrentLanguage?: () => unknown };
type LocalizationManager = { m_rgLocalesToUse?: unknown[] };
export type LanguageEnvironment = {
  SteamClient?: { Settings?: SteamSettings };
  LocalizationManager?: LocalizationManager;
  window?: { SteamClient?: { Settings?: SteamSettings }; LocalizationManager?: LocalizationManager };
  navigator?: { language?: unknown };
};

/** Steam uses both language names and locale tags, depending on its UI build. */
export function consoleLanguage(value: unknown): UiLanguage {
  const language = typeof value === "string" ? value.trim().toLowerCase().replace(/_/g, "-").replace(/^sc-/, "") : "";
  return /^(?:zh(?:-|$)|schinese$|tchinese$|chinese$|simplifiedchinese$|traditionalchinese$)/.test(language) ? "zh" : "en";
}

const usable = (value: unknown): value is string => typeof value === "string" && value.trim().length > 0;

async function within<T>(promise: Promise<T>, milliseconds: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout>;
  try {
    return await Promise.race([promise, new Promise<never>((_resolve, reject) => {
      timer = setTimeout(() => reject(new Error("ui_language_timeout")), milliseconds);
    })]);
  } finally { clearTimeout(timer!); }
}

export async function detectConsoleLanguage(
  environment: LanguageEnvironment = globalThis as LanguageEnvironment,
  timeoutMs = 1500,
): Promise<UiLanguage> {
  const settings = environment.SteamClient?.Settings ?? environment.window?.SteamClient?.Settings;
  if (typeof settings?.GetCurrentLanguage === "function") {
    try {
      const language = await within(Promise.resolve(settings.GetCurrentLanguage()), timeoutMs);
      if (usable(language)) return consoleLanguage(language);
    } catch { /* An unavailable Steam API must not prevent opening the plugin. */ }
  }
  const manager = environment.LocalizationManager ?? environment.window?.LocalizationManager;
  const locale = manager?.m_rgLocalesToUse?.[0];
  if (usable(locale)) return consoleLanguage(locale);
  // Browser/OS preferences can differ from the console. An unknown console
  // locale must use English rather than guessing from navigator.language.
  return "en";
}

/** UI and host must agree before any business view or update notification starts. */
export async function initializeConsoleLanguage(
  deliver: (language: UiLanguage) => Promise<unknown>,
  environment: LanguageEnvironment = globalThis as LanguageEnvironment,
  timeoutMs = 1500,
  deliveryTimeoutMs = 5000,
): Promise<UiLanguage> {
  const language = setUiLanguage(await detectConsoleLanguage(environment, timeoutMs));
  await within(deliver(language), deliveryTimeoutMs);
  return language;
}

/** Later mounts use the latest attempt, including a successful manual retry. */
export function createLanguageInitialization(initialize: () => Promise<UiLanguage>) {
  let current: Promise<UiLanguage>;
  const retry = () => {
    current = initialize();
    void current.catch(() => {}); // The view owns the localized retry message.
    return current;
  };
  retry();
  return { get current() { return current; }, retry };
}
