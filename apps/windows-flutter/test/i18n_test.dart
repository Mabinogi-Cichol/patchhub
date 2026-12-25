import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/app_update.dart';
import 'package:patchhub_windows/i18n/app_i18n.dart';
import 'package:patchhub_windows/i18n/generated_strings.dart';
import 'package:patchhub_windows/pages/app_update_panel.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:patchhub_windows/pages/settings_page.dart';
import 'package:patchhub_windows/presentation/desktop_select.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

import 'support/test_harness.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  setUp(() => AppI18n.current = AppI18n());
  tearDown(() => AppI18n.current = AppI18n());

  test('normalizes supported aliases and maps Flutter locales', () {
    expect(
      [
        'zh_Hans_SG',
        'zh-Hant-HK',
        ' EN_us ',
        'japanese',
        'fr-FR',
        null,
      ].map(normalizeLocaleCode),
      ['zh-CN', 'zh-TW', 'en', 'ja', 'en', 'en'],
    );
    expect(kSupportedLocales.map(toFlutterLocale), const [
      Locale('zh', 'CN'),
      Locale('zh', 'TW'),
      Locale('en'),
      Locale('ja'),
    ]);
  });

  test('persists preferences and falls back to auto on unusable input', () {
    final file = File('${tempTestDir().path}/settings/preferences.json');
    final i18n = AppI18n(preferencesFile: file);
    expect(i18n.preference, 'auto');
    for (final preference in [...kSupportedLocales, 'auto']) {
      i18n.setPreference(preference);
      expect(AppI18n(preferencesFile: file).preference, preference);
      expect(File('${file.path}.tmp').existsSync(), isFalse);
    }
    for (final input in ['{', '[]', '{"locale":"unsupported"}']) {
      file.writeAsStringSync(input);
      expect(AppI18n(preferencesFile: file).preference, 'auto');
    }
  });

  test(
    'uses shared status strings, interpolates values and retains unknown keys',
    () {
      for (final code in kSupportedLocales) {
        AppI18n.current.setPreference(code);
        expect(statusLabel('committed'), tr('codes.workflow.committed'));
        expect(statusLabel('unrecognized_status'), 'unrecognized_status');
        expect(
          tr('windows.settings.currentVersion', {'version': 'v1.2.3'}),
          contains('v1.2.3'),
        );
        expect(tr('windows.missingKey'), 'windows.missingKey');
      }
    },
  );

  testWidgets('auto tracks the platform locale and falls back to English', (
    tester,
  ) async {
    tester.platformDispatcher.localeTestValue = const Locale('zh', 'HK');
    addTearDown(tester.platformDispatcher.clearLocaleTestValue);
    await pumpApp(tester, const Scaffold());
    expect(
      tester.widget<MaterialApp>(find.byType(MaterialApp)).locale,
      const Locale('zh', 'TW'),
    );
    tester.platformDispatcher.localeTestValue = const Locale('fr', 'FR');
    await tester.pumpAndSettle();
    expect(
      tester.widget<MaterialApp>(find.byType(MaterialApp)).locale,
      const Locale('en'),
    );
  });

  testWidgets(
    'language selector updates mounted settings and persists the selection',
    (tester) async {
      tester.platformDispatcher.localeTestValue = const Locale('en');
      addTearDown(tester.platformDispatcher.clearLocaleTestValue);
      final file = File('${tempTestDir().path}/preferences.json');
      AppI18n.current = AppI18n(preferencesFile: file);
      final model = StaticAppModel();
      await pumpApp(tester, Scaffold(body: SettingsPage(model: model)));
      await tester.tapAndSettle(find.text('About'));
      expect(find.text('Language'), findsOneWidget);
      expect(find.text('Auto'), findsOneWidget);
      final select = find.byType(DesktopSelect);
      await tester.tapAndSettle(select);
      await tester.tapAndSettle(find.widgetWithText(MenuItemButton, 'English'));
      expect(tester.widget<DesktopSelect>(select).value, 'en');
      await tester.tapAndSettle(select);
      await tester.tapAndSettle(find.widgetWithText(MenuItemButton, '日本語'));
      expect(find.text('言語'), findsOneWidget);
      expect(find.text('アプリ情報'), findsWidgets);
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).locale,
        const Locale('ja'),
      );
      expect(AppI18n(preferencesFile: file).preference, 'ja');
      await tester.pumpWidget(const SizedBox.shrink());
      model.dispose();
    },
  );

  for (final code in ['en', 'ja']) {
    testWidgets(
      'library controls and settings fit the minimum window in $code',
      (tester) async {
        AppI18n.current.setPreference(code);
        final model = StaticAppModel(
          rows: [
            makeRow(
              id: 'long-title',
              name: 'A long Steam game title for the Windows library layout',
              localizedName: null,
              patches: [makePatch()],
            ),
          ],
          sources: [
            makeSource(name: 'A long user-defined subscription source name'),
          ],
        );
        final directory = tempTestDir();
        final update = AppUpdate(
          directory: directory,
          current: 'v1.2.3',
          stateFile: File('${directory.path}/state.json'),
        );
        await pumpApp(
          tester,
          AppUpdateScope(
            update: update,
            showDetails: () {},
            child: LibraryPage(model: model),
          ),
          size: const Size(850, 560),
        );
        expect(tester.takeException(), isNull);
        await tester.tapAndSettle(find.byKey(const ValueKey('long-title')));
        expect(tester.takeException(), isNull);
        final settingsButton = find.byTooltip(tr('windows.library.settings'));
        await tester.tapAndSettle(settingsButton);
        expect(find.text(tr('windows.settings.sources')), findsWidgets);
        await tester.tapAndSettle(
          find.widgetWithText(ListTile, tr('windows.settings.about')),
        );
        expect(find.text(tr('windows.settings.language')), findsOneWidget);
        await tester.tapAndSettle(find.byType(DesktopSelect));
        expect(find.widgetWithText(MenuItemButton, 'English'), findsOneWidget);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
        update.dispose();
        model.dispose();
      },
    );
  }
}
