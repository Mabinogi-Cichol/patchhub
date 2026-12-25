import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/settings_page.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('Remote settings retain the application listener across navigation', (tester) async {
    final model = AppModel(
      StubCoreClient(),
      remoteTransport: (cmd) async => switch (cmd['cmd']) {
        'start' => {'enabled': true, 'url': 'http://127.0.0.1:47625', 'access_key': '123456'},
        'stop' => {'enabled': false, 'url': null, 'access_key': null},
        _ => const {},
      },
    );
    await tester.runAsync(() => model.remote.start('127.0.0.1', port: 0));
    final url = model.remote.url!, key = model.remote.accessKey!;
    String? copied, opened;
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel('plugins.flutter.io/url_launcher'), (call) async {
      opened = (call.arguments as Map)['url'] as String;
      return true;
    });
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') copied = (call.arguments as Map)['text'] as String;
      return null;
    });
    await pumpApp(tester, Scaffold(body: SettingsPage(model: model)));
    await tester.tapAndSettle(find.widgetWithText(ListTile, 'Remote'));
    expect(find.text(url), findsOneWidget);
    expect(find.text(key), findsOneWidget);

    await tester.ensureVisible(find.text('打开网页'));
    await tester.tapAndSettle(find.text('打开网页'));
    expect(opened, url);

    await tester.ensureVisible(find.text('复制密钥'));
    await tester.tapAndSettle(find.text('复制密钥'));
    expect(copied, key);
    expect(find.text('已复制密钥'), findsOneWidget);

    await tester.tapAndSettle(find.widgetWithText(ListTile, '关于'));
    expect(model.remote.enabled, isTrue);
    await tester.tapAndSettle(find.widgetWithText(ListTile, 'Remote'));
    expect(find.text(url), findsOneWidget);

    await tester.runAsync(model.remote.stop);
    await tester.pumpAndSettle();
    expect(find.text('已关闭'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });
}
