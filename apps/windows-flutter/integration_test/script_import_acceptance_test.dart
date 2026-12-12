import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import '../test/support/test_harness.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const root = String.fromEnvironment('PATCHHUB_IMPORT_ROOT');
  const evidence = String.fromEnvironment('PATCHHUB_IMPORT_EVIDENCE');

  testWidgets(
    'native window imports a repository source by pasting Lua only and keeps it after restart',
    (tester) async {
      final config = jsonDecode(File('../../crates/core/resources/sources.json').readAsStringSync()) as Map<String, dynamic>;
      final entry = (config['sources'] as List).firstWhere((s) => (s as Map)['id'] == 'kagura-cn') as Map;
      final code = File('../../crates/core/resources/source-scripts/${(config['bundled_scripts'] as Map)[entry['adapter']]}').readAsStringSync();
      final library = Directory('$evidence/library')..createSync(recursive: true);
      final paths = FixtureCorePaths(
        binary: '$root/target/debug/patchhub-core.exe',
        stateDirectory: '$evidence/state',
        roots: [library.path],
      );
      final client = CoreClient(paths, const WireProtocol());
      final model = AppModel(client);
      const assignedId = 'kagurafan-com';
      try {
        await tester.runAsync(model.loadSources);
        await tester.pumpWidget(PatchHubApp(home: Scaffold(body: GlobalSourcesPage(model: model))));
        await tester.pumpAndSettle();
        await tester.tapAndSettle(find.text('导入脚本来源'));
        await tester.enterText(find.byKey(const ValueKey('script-code')), code);
        await tester.pump();
        await tester.tapAndSettle(find.text('保存并导入'));
        expect(find.text('Kagura Games 国内'), findsWidgets);
        final saved = await tester.runAsync(() => client.call('get_script_source', {'source_id': assignedId})) as Map;
        expect(saved['code'], code);
        File('$evidence/result.json').writeAsStringSync(jsonEncode({'source': assignedId, 'sha256': saved['sha256']}));
      } finally {
        await tester.runAsync(model.tasks.shutdown);
        model.dispose();
      }
      final reopened = CoreClient(paths, const WireProtocol());
      expect(((await reopened.call('list_sources') as Map)['sources'] as List).map((s) => (s as Map)['id']), contains(assignedId));
    },
    skip: root.isEmpty || evidence.isEmpty,
  );
}
