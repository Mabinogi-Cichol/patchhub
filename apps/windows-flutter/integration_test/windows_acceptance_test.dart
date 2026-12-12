import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/install_dialog.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:window_manager/window_manager.dart';

import '../test/support/test_harness.dart';

class _ObservedLifecycle extends AppLifecycle {
  _ObservedLifecycle(AppModel model) : super(tasks: model.tasks, onReturnToApp: model.refresh);
  bool exitObserved = false;
  @override
  Future<void> finishExit() async => exitObserved = true;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const specPath = String.fromEnvironment('PATCHHUB_NATIVE_SPEC');

  testWidgets('Windows window themes and native close cancel the real temporary ZIP task', (tester) async {
    if (specPath.isEmpty) throw StateError('Pass --dart-define=PATCHHUB_NATIVE_SPEC=<spec.json>');
    final spec = jsonDecode(File(specPath).readAsStringSync()) as Map<String, dynamic>;
    if (spec['appid'] != 42) throw StateError('Native acceptance uses synthetic AppID 42 only');
    final temp = Directory.systemTemp.resolveSymbolicLinksSync().toLowerCase();
    final roots = (spec['roots'] as List).cast<String>();
    if (roots.isEmpty ||
        roots.any((r) => !Directory(r).resolveSymbolicLinksSync().toLowerCase().startsWith('$temp${Platform.pathSeparator}'))) {
      throw StateError('Native acceptance roots must be inside the OS temporary directory');
    }
    final output = Directory(spec['evidence_directory'] as String)..createSync(recursive: true);
    final paths = FixtureCorePaths(binary: spec['binary'], stateDirectory: spec['state'], roots: roots);
    final client = CoreClient(paths, const WireProtocol());
    for (final s in (await client.call('list_sources') as Map)['sources'] as List) {
      await client.call('set_source_enabled', {'source_id': s['id'], 'enabled': false});
    }
    final model = AppModel(client);
    await model.initialize();
    final row = model.snapshot!.rows.single;
    final lifecycle = _ObservedLifecycle(model);
    await windowManager.ensureInitialized();
    await lifecycle.initialize();
    await windowManager.setTitle('PatchHub · 本地集成验收');
    await windowManager.setSize(const Size(1180, 760));
    await windowManager.show();
    final surface = GlobalKey();
    await tester.pumpWidget(RepaintBoundary(key: surface, child: PatchHubApp(home: LibraryPage(model: model))));
    await tester.pumpAndSettle();
    await tester.tapAndSettle(find.text(row.name));

    Future<void> screenshot(String name) => capturePng(
      surface,
      File('${output.path}/$name.png'),
      pixelRatio: View.of(surface.currentContext!).devicePixelRatio,
    );

    await screenshot('windows-light-management');
    await tester.tapAndSettle(find.byTooltip('外观'));
    await tester.tapAndSettle(find.ancestor(of: find.text('深色'), matching: find.byType(CheckedPopupMenuItem<ThemeMode>)));
    expect(Theme.of(tester.element(find.byType(LibraryPage))).brightness, Brightness.dark);
    await windowManager.setSize(const Size(850, 560));
    await tester.pumpAndSettle();
    await screenshot('windows-dark-minimum-patch');
    expect(tester.takeException(), isNull);

    final target = File('${spec['game_directory']}/patch.dat');
    final save = File('${spec['game_directory']}/save.dat');
    final original = await target.readAsBytes(), originalSave = await save.readAsBytes();
    final task = model.tasks.startInstall({
      'instance_id': row.id,
      'manual_download': spec['manual_download'],
      'operation': 'overwrite',
      'cleanup_policy': 'disabled',
    });
    final writing = task.events.firstWhere(
      (event) => event['stage'] == 'extracting' && (event['bytes_done'] as int) > 0,
    );
    final dialog = showInstallDialog(
      tester.element(find.byType(LibraryPage)), model: model, task: task,
      game: row.name, patch: '临时 ZIP 原生关闭验收',
    );
    await tester.pump();
    await writing;
    await windowManager.close();
    await task.done;
    await client.waitForIdle();
    await tester.pumpAndSettle();
    expect(task.controlError, isNull);
    expect(task.error, isNull);
    expect(task.running, isFalse);
    final result = task.result as Map<String, dynamic>;
    if (result['state'] == 'failed') {
      expect(task.cancelRequested, isTrue);
      expect(lifecycle.error.toString(), contains('安装未完成'));
      expect(lifecycle.exitObserved, isFalse);
      expect(lifecycle.readyToExit, isTrue);
    } else {
      expect(result['state'], 'committed');
      expect(lifecycle.exitObserved, isTrue);
    }
    await screenshot('windows-close-result');
    await File('${output.path}/native-close-result.json').writeAsString(jsonEncode({
      'native_close_observed': lifecycle.closing || lifecycle.readyToExit || lifecycle.exitObserved,
      'cancel_requested': task.cancelRequested,
      'result': result,
      'lifecycle_error': lifecycle.error?.toString(),
      'exit_observed': lifecycle.exitObserved,
      'exit_code': task.exitCode,
      'diagnostics': task.diagnostics,
    }));
    lifecycle.returnToApp();
    await client.waitForIdle();
    await tester.pumpAndSettle();
    expect(model.transactions.any((r) => r['transaction_id'] == result['transaction_id']), isTrue);
    expect(await save.readAsBytes(), originalSave);
    await target.writeAsBytes(original, flush: true);
    expect(await target.readAsBytes(), original);
    await tester.tapAndSettle(find.text('关闭结果'));
    await dialog;
    await tester.pumpWidget(const SizedBox.shrink());
    lifecycle.dispose();
    model.dispose();
    await windowManager.setPreventClose(false);
  });
}
