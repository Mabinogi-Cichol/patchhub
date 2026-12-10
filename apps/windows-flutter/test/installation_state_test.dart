import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';

import 'support/test_harness.dart';

void main() {
  test('installation refresh coalesces dirty reads and separates record/projection errors', () async {
    final firstTx = Completer<List<Map<String, dynamic>>>();
    var txCalls = 0, projCalls = 0;
    var failProj = true;
    final client = StubCoreClient(
      onCall: (m, args) {
        if (m == 'list_transactions') {
          return ++txCalls == 1 ? firstTx.future : [makeTx(id: 'tx-2')];
        }
        if (m == 'project_instances') {
          projCalls++;
          if (failProj) throw StateError('proj fail');
          return {
            'settings_revision': 1,
            'instances': [makeRow(id: 'inst-1', patchInstalled: true)],
          };
        }
        return makeScan(rows: [makeRow(id: 'inst-1')]);
      },
    );
    final model = AppModel(client)..snapshot = ScanSnapshot(makeScan(rows: [makeRow(id: 'inst-1')]));
    final f1 = model.refreshInstallation({'inst-1'});
    final f2 = model.refreshInstallation({'inst-1'});
    expect(identical(f1, f2), isTrue);
    firstTx.complete([makeTx(id: 'tx-1')]);
    final r1 = await f1;
    expect(r1.recordsError, isNull);
    expect(r1.projectionError, isNotNull);
    expect(txCalls, 2);
    expect(projCalls, 2);

    failProj = false;
    final r2 = await model.refreshInstallation({'inst-1'});
    expect(r2.recordsError, isNull);
    expect(r2.projectionError, isNull);
    expect(model.snapshot!.rows.single.patchInstalled, isTrue);
    model.dispose();
  });

  test('installation refresh triggers scan when target instance is absent from snapshot', () async {
    var scans = 0;
    final client = StubCoreClient(
      onCall: (m, _) {
        if (m == 'scan') {
          scans++;
          return makeScan(rows: [makeRow(id: 'new-inst')]);
        }
        if (m == 'project_instances') {
          return {'settings_revision': 1, 'instances': [makeRow(id: 'new-inst', patchInstalled: true)]};
        }
        if (m == 'list_sources') return makeSourcesResponse();
        return <Map<String, dynamic>>[];
      },
    );
    final model = AppModel(client);
    final result = await model.refreshInstallation({'new-inst'});
    expect(result.projectionError, isNull);
    expect(scans, 1);
    expect(model.snapshot!.rows.single.patchInstalled, isTrue);
    model.dispose();
  });
}
