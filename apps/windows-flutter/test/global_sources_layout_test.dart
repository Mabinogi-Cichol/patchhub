import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import 'support/process_fixture_client.dart';
import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('source name validation, failed draft preservation, quick refresh and update-all', (tester) async {
    var failName = true;
    final sources = [
      makeSource(id: 'pub1', name: '索引源一', enabled: true),
      makeSource(id: 'pub2', name: '索引源二', enabled: false),
      makeSource(id: 'fb1', name: '补查源一', role: 'fallback_indexer', enabled: true),
    ];
    final started = <String>[];
    final client = StubCoreClient(
      onStartProcess: ProcessFixtureClient('ok').startProcess,
      onCall: (m, args) {
        if (m == 'set_source_name') {
          if (failName) throw const CoreError('save_failed', '写入失败');
          sources.first['name'] = args['name'];
          return {'settings_revision': 2};
        }
        if (m == 'list_sources') return makeSourcesResponse(sources: sources, revision: 2);
        return makeScan();
      },
    );
    final model = _SourceTestModel(client, started)..sources = sources;
    await pumpApp(tester, Scaffold(body: GlobalSourcesPage(model: model)));

    // Collapsed quick refresh and update-all only target enabled publishers
    expect(find.byKey(const PageStorageKey('source:pub1:quick-refresh')), findsOneWidget);
    expect(find.byKey(const PageStorageKey('source:fb1:quick-refresh')), findsNothing);
    await tester.runAsync(() => tester.tap(find.byKey(const PageStorageKey('sources:update-all'))));
    final task = model.tasks.sources['update_source:pub1']!;
    await tester.runAsync(() => task.done);
    await tester.pump();
    expect(started, ['pub1']);
    expect(task.error, isNull);

    // Expand source, test blank name validation and failed save draft
    await tester.tapAndSettle(find.text('索引源一'));
    final nameField = find.byKey(const PageStorageKey('pub1:name:索引源一'));
    await tester.enterText(nameField, '   ');
    await tester.pump();
    expect(find.text('请输入来源名称'), findsOneWidget);
    expect(tester.widget<TextButton>(find.widgetWithText(TextButton, '保存名称')).onPressed, isNull);

    await tester.enterText(nameField, '新名称');
    await tester.pump();
    await tester.tapAndSettle(find.text('保存名称'));
    expect(find.byKey(const PageStorageKey('source:pub1:save-error')), findsOneWidget);

    failName = false;
    await tester.tapAndSettle(find.text('保存名称'));
    expect(find.text('新名称'), findsWidgets);
    model.dispose();
  });
}

class _SourceTestModel extends AppModel {
  _SourceTestModel(super.client, this.started);
  final List<String> started;
  @override
  startSource(String method, Map<String, Object?> arguments) {
    if (method == 'update_source') started.add(arguments['source_id'] as String);
    return super.startSource(method, arguments);
  }
}
