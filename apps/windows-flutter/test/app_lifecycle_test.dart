import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/source_tasks.dart';
import 'package:patchhub_windows/i18n/app_i18n.dart';
import 'package:patchhub_windows/presentation/desktop_toolbar.dart';

import 'support/process_fixture_client.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(() => AppI18n.current = AppI18n()..setPreference('zh-CN'));
  tearDown(() => AppI18n.current = AppI18n());
  const channel = MethodChannel('window_manager');
  void mockWm(Future<Object?>? Function(MethodCall) handler) =>
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, handler);
  tearDown(() => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));

  testWidgets('caption close enters lifecycle without native close round trip', (tester) async {
    var requested = 0;
    final calls = <String>[];
    mockWm((c) async {
      calls.add(c.method);
      return null;
    });
    await tester.pumpWidget(
      PatchHubApp(onClose: () => requested++, home: const Scaffold(body: DesktopToolbar(actions: []))),
    );
    await tester.tap(find.byTooltip('关闭'));
    await tester.pump();
    expect(requested, 1);
    expect(calls, isNot(contains('close')));
  });

  test('close awaits beforeClose and active task cancellation before hide+close', () async {
    final stopped = Completer<void>(), gate = Completer<void>(), closed = Completer<void>();
    final host = AppTasks(ProcessFixtureClient('cancel_wait', gate: gate));
    final task = host.startInstall({});
    final calls = <String>[];
    mockWm((c) async {
      calls.add(c.method);
      if (c.method == 'hide' || c.method == 'close') expect(task.running, isFalse);
      if (c.method == 'close') closed.complete();
      return null;
    });
    final lifecycle = AppLifecycle(tasks: host, beforeClose: () => stopped.future);
    await lifecycle.initialize();
    lifecycle.onWindowMinimize();
    expect(task.cancelRequested, isFalse);

    lifecycle.onWindowClose();
    expect(host.closing, isFalse);
    stopped.complete();
    gate.complete();
    await closed.future;
    expect(calls.indexOf('hide'), lessThan(calls.indexOf('close')));
    expect(lifecycle.error, isNull);
    lifecycle.dispose();
    host.dispose();
  });

  for (final (scenario, message) in const [('recover_wait', '仍需恢复'), ('failed_wait', '未完成')]) {
    test('$scenario stays visible until explicit exit after task completion', () async {
      final gate = Completer<void>(), notice = Completer<void>();
      final host = AppTasks(ProcessFixtureClient(scenario, gate: gate))..startInstall({});
      var hidden = false, destroyed = false;
      mockWm((c) async {
        if (c.method == 'hide') hidden = true;
        if (c.method == 'close') destroyed = true;
        return null;
      });
      final lifecycle = AppLifecycle(tasks: host);
      lifecycle.addListener(() {
        if (lifecycle.error != null && !notice.isCompleted) notice.complete();
      });
      lifecycle.onWindowClose();
      gate.complete();
      await notice.future;
      expect('${lifecycle.error}', contains(message));
      expect(hidden, isFalse);
      expect(destroyed, isFalse);
      expect(lifecycle.readyToExit, isTrue);
      await lifecycle.finishExit();
      expect(destroyed, isTrue);
      lifecycle.dispose();
      host.dispose();
    });
  }

  test('native close failure restores hidden window and reports error', () async {
    final calls = <String>[];
    mockWm((c) async {
      calls.add(c.method);
      if (c.method == 'close') throw PlatformException(code: 'close_failed');
      return c.method == 'isMinimized' ? false : null;
    });
    final lifecycle = AppLifecycle();
    await lifecycle.finishExit();
    expect(lifecycle.error, isA<PlatformException>());
    expect(calls, containsAllInOrder(['hide', 'close', 'show']));
    lifecycle.dispose();
  });
}
