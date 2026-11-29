# Console language progress

## 2026-11-29 — Design recorded; implementation pending

The user explicitly requested a bilingual fork and upstream PR with startup language following the console. The design above records that requested behavior. Implementation and targeted validation are pending. Existing upstream release v0.7.4 at e9a09f450e3dcb643509ffb7a5f1b82ac3cb5ad2 is the clean PR baseline.

## 2026-11-29 — Implementation and targeted validation

Implemented explicit Chinese/English presentation pairs, positional interpolation, runtime shared-language selection, Steam-language detection and a startup boundary. Chinese Steam aliases/locale tags select Chinese; other or unknown languages select English. Steam API lookup is bounded, with Steam LocalizationManager fallback and English when the console language is unknown. Browser/OS preferences are ignored. The host receives the selected locale before the business UI or frontend update notices start. Delivery failure presents a localized retry. Module-level filter/interval labels resolve at display time instead of freezing the initial locale.

Added host-local `set_ui_language`, usable before Core startup and during update recovery. Python host messages preserve their Chinese originals and English translations. The self-contained installer receives the validated locale through `PATCHHUB_UI_LANGUAGE`; it does not infer the Steam language from OS environment settings. Core protocols, paths, source URLs, dynamic content and installer validation remain unchanged.

Completed checks:

- `npm run typecheck`: passed.
- `npm run test -w apps/decky`: 124 passed, including the 115 existing Chinese behavior/presentation tests and 9 language/startup-boundary tests.
- `node scripts/test-ui-contract.mjs`: passed.
- `node scripts/test-flutter-presentation.mjs --check`: passed; the optional Flutter presentation fixtures are unchanged.
- `node apps/remote-web/build.cjs --check` and `node apps/remote-web/test.cjs`: passed; the optional web client remains unchanged.
- Python locale/integration tests: 7 passed; update tests: 14 passed; source-service tests: 20 passed; installer validation/recovery tests: 44 passed (85 total).
- Initial Python structural inverse comparison: after removing the locale helper/import/RPC/worker-environment additions and unwrapping each translated message to its Chinese argument, all four production Python files exactly match the upstream AST.

Frontend production Rollup build passed. Final source review is recorded with the PR handoff. No physical Steam Deck, real-game patch installation or published CI execution has been performed. The upstream PR preserves repository identity, automatic app updates, installer bootstrap and workflows.

## 2026-11-29 — Independent review follow-up

Fixed two startup edges identified during independent review. A corrupt app-update state file now stores only its raw diagnostic and formats the built-in prefix at snapshot time, after Steam has selected the language; subsequent and historical external diagnostics are not rewritten. Initialization now shares the latest promise, so a successful retry is reused by subsequently mounted views. Tightened unknown-console behavior to English even when browser preferences contain Chinese.

Validation of these changes: 10 locale/startup-boundary tests passed, 23 Python locale/update/process tests passed, typecheck and production build passed. The current frontend suite contains 125 tests (115 existing behavior/presentation cases plus 10 localization cases); unchanged prior passing checks were reused. Distinct targeted Python coverage is now 8 locale/integration + 14 update + 1 update-process + 20 source-service + 44 installer tests. Physical-device testing remains pending.
