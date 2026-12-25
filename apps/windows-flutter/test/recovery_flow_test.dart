import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/records_page.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('recovery confirms all games and keeps failed per-item result after refresh error', (tester) async {
    final txs = [
      makeTx(id: 'tx-a', instanceId: 'g1', state: 'applying', canFinalize: true),
      makeTx(id: 'tx-b', instanceId: 'g2', state: 'applying', canFinalize: true),
    ];
    var failProject = false;
    final client = StubCoreClient(
      onCall: (m, _) {
        if (m == 'list_transactions') return txs;
        if (m == 'recover') {
          failProject = true;
          return [makeTx(id: 'tx-a', instanceId: 'g1', state: 'failed', error: 'locked')];
        }
        if (m == 'project_instances' && failProject) throw const CoreError('refresh_failed');
        return makeScan();
      },
    );
    final row1 = makeRow(id: 'g1', name: 'Game 1', localizedName: '游戏一');
    final row2 = makeRow(id: 'g2', name: 'Game 2', localizedName: '游戏二');
    final model = StaticAppModel(rows: [row1, row2], transactions: txs, client: client);

    await pumpApp(tester, Scaffold(body: RecordsPage(model: model, row: GameRow(row1))));
    expect(find.textContaining('全局有 2 项中断记录'), findsOneWidget);
    await tester.tap(find.text('整理中断记录'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.textContaining('游戏二'), findsOneWidget);
    await tester.tapAndSettle(find.widgetWithText(FilledButton, '整理中断记录'));
    expect(find.textContaining('记录整理已返回 1 项实际结果'), findsOneWidget);
    expect(find.textContaining('locked'), findsOneWidget);
    expect(find.textContaining('状态刷新失败'), findsOneWidget);
    model.dispose();
  });
}
