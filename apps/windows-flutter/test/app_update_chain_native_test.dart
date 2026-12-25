import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/app_update.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/source_tasks.dart';
import 'package:patchhub_windows/i18n/app_i18n.dart';
import 'package:patchhub_windows/pages/app_update_panel.dart';

class _FixtureHttp extends HttpOverrides {
  _FixtureHttp(this.root);
  final Directory root;
  @override
  HttpClient createHttpClient(SecurityContext? context) => _FixtureHttpClient(root);
}

class _FixtureHttpClient implements HttpClient {
  _FixtureHttpClient(this.root);
  final Directory root;
  @override
  Future<HttpClientRequest> getUrl(Uri url) async {
    final name = url.pathSegments.last;
    if (url != Uri.parse('https://github.com/$updateRepository/releases/download/v0.3.0/$name') ||
        !const {windowsUpdateAsset, 'SHA256SUMS.txt'}.contains(name)) {
      throw StateError('Unexpected fixture URL: $url');
    }
    return _FixtureRequest(File('${root.path}/$name'));
  }
  @override
  void close({bool force = false}) {}
  @override
  dynamic noSuchMethod(Invocation i) => super.noSuchMethod(i);
}

class _FixtureRequest implements HttpClientRequest {
  _FixtureRequest(this.file);
  final File file;
  @override
  Future<HttpClientResponse> close() async => _FixtureResponse(file);
  @override
  dynamic noSuchMethod(Invocation i) => super.noSuchMethod(i);
}

class _FixtureResponse extends Stream<List<int>> implements HttpClientResponse {
  _FixtureResponse(this.file);
  final File file;
  @override
  int get contentLength => file.lengthSync();
  @override
  int get statusCode => 200;
  @override
  List<RedirectInfo> get redirects => [];
  @override
  StreamSubscription<List<int>> listen(void Function(List<int>)? onData, {Function? onError, void Function()? onDone, bool? cancelOnError}) =>
      file.openRead().listen(onData, onError: onError, onDone: onDone, cancelOnError: cancelOnError);
  @override
  dynamic noSuchMethod(Invocation i) => super.noSuchMethod(i);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(() => AppI18n.current = AppI18n()..setPreference('zh-CN'));
  tearDown(() => AppI18n.current = AppI18n());
  final path = Platform.environment['PATCHHUB_UPDATE_FIXTURE'];
  testWidgets('confirmed update downloads, validates and hands off to the real Windows updater', (tester) async {
    if (path == null) return;
    HttpOverrides.global = _FixtureHttp(Directory(path));
    final closed = Completer<void>();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(const MethodChannel('window_manager'), (c) async {
      if (c.method == 'close' && !closed.isCompleted) closed.complete();
      return null;
    });
    final update = AppUpdate(
      directory: Directory('$path/program'),
      current: '0.2.9',
      stateFile: File('${Platform.environment['APPDATA']}/PatchHub/updates/state.json'),
      checkRelease: () async {
        final rel = jsonDecode(await File('$path/release.json').readAsString()) as Map<String, dynamic>;
        final assets = (rel['assets'] as List).cast<Map<String, dynamic>>();
        return {
          'state': 'available', 'current': '0.2.9', 'tag': rel['tag_name'], 'release_id': rel['id'], 'notes': rel['body'] ?? '',
          'asset': assets.singleWhere((i) => i['name'] == windowsUpdateAsset),
          'sums': assets.singleWhere((i) => i['name'] == 'SHA256SUMS.txt'),
        };
      },
    );
    final lifecycle = AppLifecycle(
      tasks: AppTasks(CoreClient(CorePaths(binary: '$path/program/patchhub-core.exe', stateDirectory: '$path/state'), const WireProtocol())),
    );
    try {
      await tester.runAsync(update.initialize);
      await lifecycle.initialize();
      await tester.pumpWidget(
        PatchHubApp(home: AppUpdatePanel(update: update, lifecycle: lifecycle, child: const Scaffold(body: Center(child: Text('隔离旧版客户端'))))),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('查看更新'));
      await tester.pumpAndSettle();
      await tester.runAsync(() async {
        await tester.tap(find.text('下载更新'));
        while (update.result['state'] == 'downloading') {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
      });
      expect(update.result['state'], 'ready');
      await tester.pump();
      await tester.runAsync(() async {
        await tester.tap(find.text('重启并更新'));
        while (!closed.isCompleted) {
          if (update.result['state'] == 'failed') throw StateError('${update.result['error']}');
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
      });
      await tester.runAsync(() => File('$path/ui-confirmed.json').writeAsString(
        jsonEncode({'downloaded_and_verified': true, 'confirmed_in_ui': true, 'normal_close_requested': true}),
        flush: true,
      ));
      await tester.pumpWidget(const SizedBox.shrink());
    } finally {
      lifecycle.dispose();
      update.dispose();
      HttpOverrides.global = null;
    }
  }, skip: path == null, timeout: const Timeout(Duration(minutes: 2)));
}
