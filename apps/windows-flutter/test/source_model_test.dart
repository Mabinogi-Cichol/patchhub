import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import 'support/process_fixture_client.dart';
import 'support/test_harness.dart';

class _SourceModelClient extends ProcessFixtureClient {
  _SourceModelClient() : super('cancel_wait');
  bool failProject = false;
  @override
  Future<Object?> call(String method, [Map<String, Object?> args = const {}]) async {
    if (method == 'scan') return makeScan(rows: [makeRow()]);
    if (method == 'list_transactions') return <Object>[];
    if (method == 'list_sources') {
      return makeSourcesResponse(
        sources: [makeSource(id: 'pub', name: '索引源')],
        onOpen: [{'source_id': 'pub', 'force': true}],
      );
    }
    if (method == 'set_source_enabled') return {'settings_revision': 2};
    if (method == 'project_instances' && failProject) throw StateError('proj fail');
    return {'settings_revision': 2, 'instances': [makeRow()]};
  }
}

void main() {
  useChineseStrings();
  test('initialization forces due updates, deduplicates tasks, and keeps saved revision on projection error', () async {
    final client = _SourceModelClient();
    final model = AppModel(client);
    await model.initialize();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    final task = model.tasks.sources['update_source:pub'];
    expect(task?.running, isTrue);
    expect(task?.arguments['force'], isTrue);

    await model.schedulerTick(onOpen: true);
    expect(identical(model.tasks.sources['update_source:pub'], task), isTrue);

    client.failProject = true;
    await model.mutate('set_source_enabled', {'source_id': 'pub', 'enabled': false});
    expect(model.settingsRevision, 2);
    expect(model.stateRefreshError.toString(), contains('版本 2'));

    await model.tasks.shutdown();
    model.dispose();
  });

  testWidgets('source cards default folded and toggling performs no core call', (tester) async {
    final client = StubCoreClient();
    final model = StaticAppModel(sources: [makeSource(id: 's1', name: '折叠源')], client: client);
    await pumpApp(tester, Scaffold(body: GlobalSourcesPage(model: model)));
    expect(find.text('调度与地址详情'), findsNothing);
    await tester.tapAndSettle(find.text('折叠源'));
    expect(find.text('调度与地址详情'), findsOneWidget);
    expect(client.calls, isEmpty);
    model.dispose();
  });
}
