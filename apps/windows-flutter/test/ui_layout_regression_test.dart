import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:patchhub_windows/pages/records_page.dart';
import 'package:patchhub_windows/presentation/desktop_select.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  for (final (size, scale) in const [
    (Size(850, 560), 1.0),
    (Size(850, 560), 1.5),
    (Size(1440, 900), 1.0),
  ]) {
    testWidgets('library and patch detail stay overflow-free at $size scale=$scale', (tester) async {
      final row = makeRow(
        id: 'g1',
        name: 'Very Long Steam Game Name For Layout Regression Verification',
        localizedName: '超长中文游戏名称用于验证响应式布局',
        libraryPath: r'\\?\D:\VeryLongSteamLibraryPath\Folder\SubFolder',
        installPath: r'\\?\D:\VeryLongSteamLibraryPath\steamapps\common\VeryLongGameDirectoryName',
        patches: [makePatch(name: '主补丁')],
        discovery: {
          'status': 'publisher_match',
          'candidates': [makeCandidate(patchTitle: '主补丁')],
        },
      );
      final model = StaticAppModel(
        rows: [row],
        sources: [makeSource()],
        transactions: [makeTx(id: 'tx-1', instanceId: 'g1'), makeTx(id: 'tx-2', instanceId: 'g1', state: 'failed', error: 'err')],
      );
      await pumpApp(tester, LibraryPage(model: model), size: size, textScale: scale);
      expect(tester.takeException(), isNull);
      await tester.tapAndSettle(find.byKey(const ValueKey('g1')));
      expect(tester.takeException(), isNull);
      expect(find.byKey(const ValueKey('patch-floating-actions')), findsOneWidget);

      // Expand game info and technical details at standard scale
      if (scale == 1.0) {
        final detailList = find.byKey(const PageStorageKey('g1:candidate:src:cand-1:management'));
        await tester.drag(detailList, const Offset(0, -1200));
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('更多游戏信息'));
        await tester.tapAndSettle(find.text('更多游戏信息'));
        expect(find.byKey(const ValueKey('game-install-path')), findsOneWidget);
        expect(find.byKey(const ValueKey('game-library-path')), findsOneWidget);

        await tester.drag(detailList, const Offset(0, -1200));
        await tester.pumpAndSettle();
        await tester.ensureVisible(find.text('文件与技术详情'));
        await tester.tapAndSettle(find.text('文件与技术详情'));
        expect(find.byKey(const PageStorageKey('release-details')), findsOneWidget);
      }
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
      model.dispose();
    });
  }

  testWidgets('DesktopSelect opens, selects option, and keeps anchor visible', (tester) async {
    var selected = 'a';
    await pumpApp(
      tester,
      Scaffold(
        body: StatefulBuilder(
          builder: (_, setState) => Padding(
            padding: const EdgeInsets.all(24),
            child: DesktopSelect(
              label: '镜像选择',
              value: selected,
              options: const [(value: 'a', label: '镜像 A'), (value: 'b', label: '镜像 B')],
              onSelected: (v) => setState(() => selected = v),
            ),
          ),
        ),
      ),
    );
    await tester.tapAndSettle(find.byKey(const ValueKey('desktop-select-field')));
    expect(find.text('镜像 B'), findsOneWidget);
    await tester.tapAndSettle(find.text('镜像 B'));
    expect(selected, 'b');
    expect(tester.takeException(), isNull);
  });

  testWidgets('RecordsPage expands records independently and displays details', (tester) async {
    final rowMap = makeRow(id: 'g1', patches: [makePatch()]);
    final model = StaticAppModel(
      rows: [rowMap],
      transactions: [
        makeTx(id: 'tx-1', instanceId: 'g1', state: 'committed'),
        makeTx(id: 'tx-2', instanceId: 'g1', state: 'failed', error: 'io_error'),
      ],
    );
    await pumpApp(tester, Scaffold(body: RecordsPage(model: model, row: GameRow(rowMap))));
    await tester.tapAndSettle(find.byKey(const PageStorageKey('record:tx-2')));
    expect(find.textContaining('具体原因：io_error'), findsOneWidget);
    expect(find.textContaining('事务：tx-1'), findsNothing);
    model.dispose();
  });

  testWidgets('long read errors stay scrollable and keep library usable', (tester) async {
    final model = StaticAppModel(rows: [makeRow()])
      ..error = CoreError('scan_failed', List.filled(40, '长错误诊断信息').join('\n'));
    await pumpApp(tester, LibraryPage(model: model), size: const Size(850, 560));
    expect(find.text('游戏库读取失败'), findsOneWidget);
    await tester.tapAndSettle(find.text('查看原因'));
    expect(find.text('读取与刷新详情'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.tapAndSettle(find.text('关闭'));
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('PatchManagementPage renders without errors on discovery-only candidate', (tester) async {
    final rowMap = makeRow(
      id: 'g2',
      discovery: {
        'status': 'fallback_match',
        'candidates': [makeCandidate(candidateId: 'c1', patchTitle: '发现补丁')],
      },
    );
    final model = StaticAppModel(rows: [rowMap], sources: [makeSource()]);
    await pumpPatch(tester, model);
    expect(find.text('未找到下载链接'), findsOneWidget);
    expect(tester.takeException(), isNull);
    model.dispose();
  });
}
