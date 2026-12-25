import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/app_update.dart';
import 'package:patchhub_windows/pages/app_update_panel.dart';
import 'package:patchhub_windows/pages/settings_page.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('banner, dialog states, skip, download progress and previous outcome', (tester) async {
    final dir = tempTestDir('update-panel-');
    final stateFile = File('${dir.path}/state.json');
    File('${dir.path}/last-update-result.json').writeAsStringSync(
      '{"target":"${dir.path.replaceAll('\\', '\\\\')}","state":"failed","error":"Application still running in target directory"}',
    );
    var release = <String, dynamic>{
      'state': 'up_to_date',
      'current': '0.8.0',
    };
    final update = AppUpdate(
      directory: dir,
      current: '0.8.0',
      stateFile: stateFile,
      checkRelease: () async => release,
    );
    final lifecycle = AppLifecycle();

    await tester.runAsync(() => update.initialize());
    await pumpApp(
      tester,
      AppUpdatePanel(update: update, lifecycle: lifecycle, child: const Scaffold(body: AboutPage())),
    );
    expect(find.byKey(const ValueKey('app-update-banner')), findsNothing);
    expect(find.text('当前已是最新正式版'), findsOneWidget);

    // Available release shows banner and dialog
    release = {
      'state': 'available',
      'current': '0.8.0',
      'tag': 'v0.9.0',
      'newer': true,
      'notes': '新功能说明',
      'page': 'https://example.com/release',
    };
    await tester.runAsync(() => update.check(manual: true));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('app-update-banner')), findsOneWidget);
    expect(find.text('发现新版本 v0.9.0'), findsOneWidget);

    await tester.tapAndSettle(find.text('查看更新').first);
    expect(find.textContaining('更新目录中还有 PatchHub 进程在运行'), findsOneWidget);
    expect(find.text('新功能说明'), findsOneWidget);

    // Downloading state shows progress and cancel
    update.result = {...release, 'state': 'downloading'};
    update.bytes = 512;
    update.total = 1024;
    update.notifyListeners();
    await tester.pump();
    expect(find.textContaining('50%'), findsOneWidget);
    expect(find.text('取消下载'), findsOneWidget);

    // Failed TLS error shows friendly message and retry
    update.result = {...release, 'state': 'failed', 'error': 'HandshakeException: reset'};
    update.notifyListeners();
    await tester.pump();
    expect(find.textContaining('TLS 握手中断'), findsOneWidget);
    expect(find.text('重新检查'), findsOneWidget);

    // Ready & skip hides banner
    update.result = {...release, 'state': 'ready'};
    update.notifyListeners();
    await tester.pump();
    expect(find.text('重启并更新'), findsOneWidget);
    await tester.runAsync(() => update.skip());
    await tester.pump();
    expect(find.byKey(const ValueKey('app-update-banner')), findsNothing);

    await tester.pumpWidget(const SizedBox.shrink());
    update.dispose();
    lifecycle.dispose();
  });
}
