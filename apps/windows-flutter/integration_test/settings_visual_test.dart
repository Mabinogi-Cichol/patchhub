import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/app_update.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/app_update_panel.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:window_manager/window_manager.dart';

import '../test/support/test_harness.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('native settings layouts with fixture data only', (tester) async {
    await windowManager.ensureInitialized();
    await windowManager.setTitleBarStyle(TitleBarStyle.hidden, windowButtonVisibility: false);
    await windowManager.setMinimumSize(const Size(850, 560));
    final output = Directory('../../.artifacts/windows-settings/visual')..createSync(recursive: true);
    final dir = tempTestDir('settings-visual-');
    for (final dark in [true, false]) {
      for (final size in [const Size(1180, 760), const Size(850, 560)]) {
        await windowManager.setSize(size);
        await windowManager.show();
        final model = AppModel(StubCoreClient(onCall: (m, _) {
          if (m == 'cache_status' || m == 'game_cache_status') {
            return {'total_bytes': 1024, 'entries': 1, 'diagnostics': []};
          }
          if (m == 'list_sources') return makeSourcesResponse(sources: [makeSource()]);
          if (m == 'list_transactions') return <Map<String, dynamic>>[];
          return makeScan();
        }));
        final update = AppUpdate(
          directory: dir,
          current: '0.3.0',
          stateFile: File('${dir.path}/state.json'),
          checkRelease: () async => {'state': 'available', 'current': '0.3.0', 'tag': 'v0.4.0', 'notes': '测试发行说明'},
        );
        final key = GlobalKey();
        await tester.pumpWidget(visualApp(
          key,
          AppUpdatePanel(update: update, lifecycle: AppLifecycle(), child: LibraryPage(model: model)),
          size.width == 850 ? 1.5 : 1,
        ));
        PatchHubApp.setThemeMode(tester.element(find.byType(LibraryPage)), dark ? ThemeMode.dark : ThemeMode.light);
        await tester.pumpAndSettle();
        await tester.tapAndSettle(find.widgetWithText(TextButton, '设置'));
        for (final (label, file) in [('全局来源', 'sources'), ('缓存管理', 'cache'), ('关于', 'about')]) {
          await tester.tapAndSettle(find.widgetWithText(ListTile, label));
          await tester.sendKeyEvent(LogicalKeyboardKey.tab);
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          await capturePng(key, File('${output.path}/${dark ? 'dark' : 'light'}-${size.width.toInt()}-$file.png'));
        }
        await tester.pumpWidget(const SizedBox.shrink());
        model.dispose();
        update.dispose();
      }
    }
  });
}
