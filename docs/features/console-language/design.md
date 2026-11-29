# Decky console language localization

## Goal and scope

At each Decky plugin startup, select Chinese for Chinese Steam interface locales and English for every other or unavailable locale. Preserve the existing Chinese presentation and reviewed English translation. Localize built-in interface and host/installer messages; do not translate dynamic game names, patch titles, source names, user content, script code, protocol IDs or paths. Optional standalone web/Windows clients keep their current language unless they explicitly select another shared-UI locale.

## Design

Use dependency-free bilingual message helpers with explicit Chinese/English pairs and positional interpolation. The shared presentation helper defaults to Chinese to preserve existing optional clients. Decky waits for a bounded Steam interface-language lookup before mounting business UI. Lookup precedence: SteamClient.Settings.GetCurrentLanguage(), Steam LocalizationManager, then English. The first usable Steam value decides; unknown values select English. Browser/OS preferences and other preference-list entries cannot override the console language.

Initialize the same en/zh locale in the Python host through a narrow host-only RPC before backend-dependent UI work begins. Do not alter the Rust protocol, core runtime or patch source handling. Forward that locale to the self-contained application-update installer using one explicit environment value. Keep installer validation and recovery semantics unchanged. Locale selection is runtime-only and does not migrate user data.

Avoid frozen module-level translated labels: resolve labels when displayed. Add focused tests for Chinese aliases, non-Chinese/unknown language, unavailable or hanging Steam APIs, initial UI gating, backend delivery, interpolation and unchanged dynamic content.

## Acceptance

- Chinese Steam locale renders original Chinese labels and host messages.
- English and all non-Chinese/unknown locales render English.
- Initial rendering and initial business RPCs wait for language selection/delivery.
- Failed or unavailable Steam language access has a bounded fallback.
- Dynamic game/source/patch/user strings remain byte-for-byte unchanged.
- Existing Chinese behavior tests pass; English and locale-delivery tests pass.
- Typecheck and frontend/package builds pass; no claim of physical Steam Deck testing.
- The upstream change contains localization only, without fork branding, updater suppression, repository changes, bootstrap replacement or workflow changes.
