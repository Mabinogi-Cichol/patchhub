import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_task.dart';
import 'package:patchhub_windows/pages/script_source_editor.dart';

import 'support/test_harness.dart';

Map<String, String> _bundledEntries() {
  final cfg = jsonDecode(File('../../crates/core/resources/sources.json').readAsStringSync()) as Map<String, dynamic>;
  final scripts = cfg['bundled_scripts'] as Map<String, dynamic>;
  return {
    for (final raw in cfg['sources'] as List)
      (raw as Map)['id'] as String: File('../../crates/core/resources/source-scripts/${scripts[raw['adapter']]}').readAsStringSync(),
  };
}

Directory _prepareLibrary(String path) {
  final lib = Directory('$path/library');
  for (final (appid, name) in const [(1227890, 'Summer Memories'), (2303800, 'My Life as a Cult Leader')]) {
    Directory('${lib.path}/steamapps/common/$name').createSync(recursive: true);
    File('${lib.path}/steamapps/appmanifest_$appid.acf').writeAsStringSync(
      '"AppState" { "appid" "$appid" "name" "$name" "installdir" "$name" "StateFlags" "4" }',
    );
  }
  return lib;
}

CoreClient _emptyClient(String binary, Directory temp) => CoreClient(
  FixtureCorePaths(
    binary: File(binary).absolute.path,
    stateDirectory: '${temp.path}/state',
    roots: [_prepareLibrary(temp.path).path],
  ),
  const WireProtocol(),
);

void main() {
  final emptyCore = Platform.environment['PATCHHUB_EMPTY_CORE'];
  final ready = emptyCore != null && File(emptyCore).existsSync();

  testWidgets('empty build imports every bundled source with zero form fields', (tester) async {
    final temp = tempTestDir('patchhub-empty-');
    final client = _emptyClient(emptyCore!, temp);
    final entries = _bundledEntries();
    expect(entries, isNotEmpty);
    await tester.runAsync(() async => expect((await client.call('list_sources') as Map)['sources'], isEmpty));

    final importedIds = <String>{};
    for (final e in entries.entries) {
      Map<String, Object?>? submitted;
      await tester.pumpWidget(MaterialApp(home: ScriptSourceEditor(onSave: (p) async => submitted = p)));
      await tester.enterText(find.byKey(const ValueKey('script-code')), e.value);
      await tester.tapAndSettle(find.byType(FilledButton));
      expect(submitted, isNotNull, reason: e.key);
      expect(submitted!.containsKey('rule'), isFalse);
      final saved = await tester.runAsync(() async {
        final added = await client.call('import_script_source', submitted!) as Map;
        final id = (added['rule'] as Map)['id'] as String;
        importedIds.add(id);
        return client.call('get_script_source', {'source_id': id});
      }) as Map;
      expect(saved['code'], e.value);
      expect(saved['rule']['adapter'], 'lua');
    }
    final listed = (await tester.runAsync(() => client.call('list_sources')) as Map)['sources'] as List;
    expect(listed.map((s) => (s as Map)['id']).toSet(), importedIds);
    expect(listed.length, entries.length);
  }, skip: !ready);

  test('restored sources refresh against the real sites and dual ids agree', () async {
    final temp = tempTestDir('patchhub-empty-live-');
    final client = _emptyClient(emptyCore!, temp);
    final entries = _bundledEntries();
    expect(entries, isNotEmpty);
    Future<dynamic> runTask(String method, [Map<String, Object?> args = const {}]) async {
      final t = CoreTask.start(client, method, args);
      await t.done;
      if (t.error != null) throw StateError('$method failed: ${t.error}');
      return t.result;
    }

    final ids = <String, String>{};
    for (final e in entries.entries) {
      final added = await client.call('import_script_source', {'api_version': 1, 'code': e.value}) as Map;
      ids[e.key] = (added['rule'] as Map)['id'] as String;
    }
    for (final key in const ['kagura-cn', 'kagura-en', 'yozakura']) {
      final res = await runTask('update_source', {'source_id': ids[key]!, 'force': true}) as Map;
      expect(res['complete'], true);
      expect((res['status'] as Map)['entry_count'], greaterThan(0));
    }
    final scan = await client.call('scan') as Map;
    expect(scan['installs'] as List, isNotEmpty);
    expect((await runTask('match_games') as Map).keys, isNotEmpty);
  }, skip: !ready, timeout: const Timeout(Duration(minutes: 8)));
}
