import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/source_browser.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import '../test/support/test_harness.dart';

class _ObservedClient extends CoreClient {
  _ObservedClient(super.paths, super.protocol);
  int browserCalls = 0;
  @override
  SourceBrowserSession openSourceBrowser(Future<void> cancelled) {
    browserCalls++;
    return super.openSourceBrowser(cancelled);
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const root = String.fromEnvironment('PATCHHUB_BROWSER_ROOT');
  const evidence = String.fromEnvironment('PATCHHUB_BROWSER_EVIDENCE');

  testWidgets(
    'ordinary update and scheduler use the real background browser without manual steps',
    (tester) async {
      final library = Directory('$evidence/library');
      await Directory('${library.path}/steamapps/common/Sacrifice').create(recursive: true);
      await File('${library.path}/steamapps/appmanifest_3137110.acf').writeAsString(
        '"AppState" { "appid" "3137110" "name" "SACRIFICE VILLAINS" "installdir" "Sacrifice" "StateFlags" "4" }',
      );
      final paths = FixtureCorePaths(
        binary: '$root/target/release/patchhub-core.exe',
        stateDirectory: '$evidence/state',
        roots: [library.path],
      );
      final client = _ObservedClient(paths, const WireProtocol());
      final model = AppModel(client);
      try {
        await tester.runAsync(model.loadSources);
        await tester.pumpWidget(PatchHubApp(home: Scaffold(body: GlobalSourcesPage(model: model))));
        await tester.pumpAndSettle();
        await tester.tapAndSettle(find.text('Shiravune'));
        final button = find.text('更新来源索引').first;
        await tester.ensureVisible(button);
        await tester.tap(button);
        final ordinary = model.tasks.sources['update_source:patchmoe']!;
        await tester.runAsync(() async {
          await ordinary.done;
          await client.waitForIdle();
        });
        expect(ordinary.error, isNull, reason: '${ordinary.error}\n${ordinary.diagnostics}');
        expect(ordinary.result['complete'], true);
        expect(find.text('在网页验证并更新'), findsNothing);
        File('$evidence/result.json').writeAsStringSync(
          jsonEncode({'browser_calls': client.browserCalls, 'complete': ordinary.result['complete']}),
        );
      } finally {
        await tester.runAsync(model.tasks.shutdown);
        model.dispose();
      }
    },
    skip: root.isEmpty || evidence.isEmpty,
  );
}
