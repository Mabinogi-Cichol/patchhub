import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/cache_page.dart';
import 'package:patchhub_windows/pages/settings_page.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('settings navigation, download cache cleanup, busy error, and partial retry', (tester) async {
    var cacheBytes = 2048;
    var cleanupStatus = 'partial';
    var throwBusy = false;
    final client = StubCoreClient(
      onCall: (method, args) {
        switch (method) {
          case 'cache_status':
            return {
              'total_bytes': cacheBytes,
              'entries': cacheBytes > 0 ? 2 : 0,
              'diagnostics': [
                {'code': 'stat_failed', 'detail': 'locked'},
              ],
            };
          case 'game_cache_status':
            return {'total_bytes': 1024, 'entries': 1, 'diagnostics': []};
          case 'cleanup_cache':
            if (throwBusy) throw const CoreError('installer_busy');
            cacheBytes = cleanupStatus == 'completed' ? 0 : 512;
            return {
              'status': cleanupStatus,
              'removed_bytes': 1536,
              'failures': cleanupStatus == 'partial'
                  ? [{'code': 'in_use', 'detail': 'file.tmp'}]
                  : [],
            };
          case 'cleanup_game_cache':
            return {'status': 'completed', 'removed_bytes': 1024, 'failures': []};
          case 'list_sources':
            return makeSourcesResponse();
          case 'list_transactions':
            return <Map<String, dynamic>>[];
          default:
            return makeScan();
        }
      },
    );
    final model = AppModel(client);
    await pumpApp(tester, Scaffold(body: SettingsPage(model: model)), size: const Size(1180, 760));
    await tester.tapAndSettle(find.text('缓存管理'));
    expect(find.text('2.00 KB'), findsOneWidget);
    expect(find.text('部分文件无法统计 · 已统计 2 项'), findsOneWidget);

    // Cancel confirmation dialog does not invoke cleanup
    await tester.tapAndSettle(find.text('清理缓存'));
    await tester.tapAndSettle(find.text('取消'));
    expect(client.calls.where((c) => c.$1 == 'cleanup_cache'), isEmpty);

    // Partial cleanup shows failures and retry button
    await tester.tapAndSettle(find.text('清理缓存'));
    await tester.tapAndSettle(find.widgetWithText(FilledButton, '清理缓存').last);
    expect(find.textContaining('部分清理完成'), findsOneWidget);
    expect(find.text('重试清理'), findsOneWidget);

    // Busy error displays distinct message
    throwBusy = true;
    await tester.tapAndSettle(find.text('重试清理'));
    await tester.tapAndSettle(find.widgetWithText(FilledButton, '清理缓存').last);
    expect(find.textContaining('有安装任务正在使用缓存'), findsOneWidget);

    // Game cache cleanup refreshes model
    final cacheList = find.byKey(const PageStorageKey('settings-cache'));
    await tester.drag(cacheList, const Offset(0, -600));
    await tester.pumpAndSettle();
    await tester.tapAndSettle(find.widgetWithText(FilledButton, '清理游戏缓存'));
    await tester.tapAndSettle(find.widgetWithText(FilledButton, '清理游戏缓存').last);
    expect(client.calls.any((c) => c.$1 == 'cleanup_game_cache'), isTrue);
    expect(client.calls.any((c) => c.$1 == 'scan'), isTrue);
    model.dispose();
  });

  testWidgets('game cache cleanup disables while source task runs', (tester) async {
    final model = StaticAppModel(
      client: StubCoreClient(
        onCall: (m, _) => {'total_bytes': 1024, 'entries': 1, 'diagnostics': []},
      ),
    );
    await pumpApp(tester, Scaffold(body: CachePage(model: model.cache, sourceTaskRunning: true)));
    expect(find.text('有订阅源更新或游戏匹配任务正在进行，请任务结束后重试。'), findsOneWidget);
    expect(tester.widget<FilledButton>(find.widgetWithText(FilledButton, '清理游戏缓存')).onPressed, isNull);
    model.dispose();
  });
}
