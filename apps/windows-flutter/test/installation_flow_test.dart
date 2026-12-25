import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/install_dialog.dart';

import 'support/process_fixture_client.dart';
import 'support/test_harness.dart';

class _InstallModel extends AppModel {
  _InstallModel(String scenario, {this.failRefresh = false}) : super(ProcessFixtureClient(scenario)) {
    snapshot = scanFixture();
  }
  final bool failRefresh;
  int refreshCalls = 0;

  @override
  Future<InstallationRefreshResult> refreshInstallation(Set<String> instanceIds) async {
    refreshCalls++;
    return InstallationRefreshResult(projectionError: failRefresh ? '模拟刷新失败' : null);
  }
}

void main() {
  useChineseStrings();
  testWidgets('modal install keeps window controls reachable and Escape cancels once', (tester) async {
    const channel = MethodChannel('window_manager');
    final calls = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      calls.add(call.method);
      return call.method == 'isMaximized' || call.method == 'isFullScreen' ? false : null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

    final model = _InstallModel('cancel_wait');
    var closeRequests = 0;
    tester.view.physicalSize = const Size(850, 560);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      PatchHubApp(
        onClose: () => closeRequests++,
        home: Builder(
          builder: (ctx) => Scaffold(
            body: TextButton(
              onPressed: () => showInstallDialog(
                ctx,
                model: model,
                task: model.tasks.startInstall({'instance_id': model.snapshot!.rows.single.id}),
                game: '测试游戏',
                patch: '测试补丁',
              ),
              child: const Text('打开安装'),
            ),
          ),
        ),
      ),
    );
    await tester.runAsync(() => tester.tap(find.text('打开安装')));
    await tester.pump();
    await tester.pump();
    await tester.tap(find.byTooltip('最小化'));
    await tester.tap(find.byTooltip('关闭'));
    expect(calls, contains('minimize'));
    expect(closeRequests, 1);

    final task = model.tasks.installation!;
    await tester.runAsync(() => tester.sendKeyEvent(LogicalKeyboardKey.escape));
    await tester.pump();
    expect(find.text('正在取消…'), findsOneWidget);
    await tester.runAsync(() => task.done);
    await tester.pumpAndSettle();
    expect(find.text('已取消安装'), findsOneWidget);
    await tester.tapAndSettle(find.text('关闭结果'));
    expect(task.diagnostics, contains('cancel_count=1'));
    model.dispose();
  });

  testWidgets('cleanup failure, refresh failure, and closing skip refresh', (tester) async {
    // Cleanup failure stays busy until receipt
    final cleanupModel = _InstallModel('cleanup_wait');
    await pumpPatch(tester, cleanupModel);
    await tester.runAsync(() => tester.tap(find.text('安装补丁')));
    await tester.pump();
    await tester.runAsync(() async {
      final task = cleanupModel.tasks.installation!;
      if (task.progress?['stage'] != 'cleanup') await task.events.first;
    });
    await tester.pump();
    expect(find.text('正在清理'), findsWidgets);
    expect(find.text('安装完成'), findsNothing);
    await tester.runAsync(() async {
      await cleanupModel.tasks.installation!.cancel();
      await cleanupModel.tasks.installation!.done;
    });
    await tester.pumpAndSettle();
    expect(find.textContaining('cleanup_failed'), findsOneWidget);
    await tester.tapAndSettle(find.text('关闭结果'));
    cleanupModel.dispose();

    // Completed receipt survives failed state refresh
    final refreshFailModel = _InstallModel('ok', failRefresh: true);
    await pumpPatch(tester, refreshFailModel);
    await tester.runAsync(() => tester.tap(find.text('安装补丁')));
    await tester.pump();
    await tester.runAsync(() => refreshFailModel.tasks.installation!.done);
    await tester.pumpAndSettle();
    expect(find.textContaining('模拟刷新失败'), findsOneWidget);
    expect(refreshFailModel.refreshCalls, 1);
    await tester.tapAndSettle(find.text('关闭结果'));
    refreshFailModel.dispose();

    // Closing skips refresh without claiming refresh failure
    final closingModel = _InstallModel('cancel_wait');
    await pumpPatch(tester, closingModel);
    await tester.runAsync(() => tester.tap(find.text('安装补丁')));
    await tester.pump();
    await tester.runAsync(() async {
      closingModel.tasks.closing = true;
      await closingModel.tasks.installation!.cancel();
      await closingModel.tasks.installation!.done;
    });
    await tester.pumpAndSettle();
    expect(find.textContaining('应用正在关闭'), findsOneWidget);
    expect(closingModel.refreshCalls, 0);
    closingModel.dispose();
  });

  testWidgets('unavailable dynamic selection has no retired local ZIP input', (tester) async {
    final model = StaticAppModel(
      rows: [
        makeRow(
          patches: [
            makePatch(
              available: false,
              blockers: [
                {'code': 'source_not_enabled', 'detail': '已停用'},
              ],
            ),
          ],
        ),
      ],
    );
    await pumpPatch(tester, model);
    expect(find.textContaining('本地 ZIP'), findsNothing);
    expect(tester.widget<FilledButton>(find.widgetWithText(FilledButton, '安装补丁')).onPressed, isNull);
    model.dispose();
  });
}
