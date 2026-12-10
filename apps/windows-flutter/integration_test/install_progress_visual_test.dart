import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/steam_artwork.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/install_dialog.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:window_manager/window_manager.dart';

import '../test/support/process_fixture_client.dart';
import '../test/support/test_harness.dart';

class _ProgressVisualModel extends AppModel {
  _ProgressVisualModel(String scenario) : super(ProcessFixtureClient(scenario)) {
    snapshot = scanFixture();
  }
  @override
  Future<void> initialize() async {}
  @override
  Future<InstallationRefreshResult> refreshInstallation(Set<String> instanceIds) async =>
      const InstallationRefreshResult();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const outputPath = String.fromEnvironment('PATCHHUB_VISUAL_OUTPUT');

  testWidgets('installation dialog native visual matrix', (tester) async {
    await windowManager.ensureInitialized();
    await windowManager.setTitleBarStyle(TitleBarStyle.hidden);
    final art = SteamArtworkStore(languageForRoot: (_) => 'schinese');
    final artwork = Future.value(await art.load(1011940));
    final output = outputPath.isEmpty ? null : Directory(outputPath);
    await output?.create(recursive: true);
    final captures = <String>[];

    for (final dark in [true, false]) {
      for (final compact in [false, true]) {
        final model = _ProgressVisualModel('cancel_wait');
        final row = model.snapshot!.rows.single;
        row.game['localized_name'] = '冲突的意志';
        row.game['appid'] = 1011940;
        final task = model.tasks.startInstall({});
        await task.events.first;
        task.progress = {
          ...task.progress!,
          'stage': 'downloading',
          'substage': null,
          'bytes_done': 84000000,
          'total_bytes': 200000000,
        };
        task.downloadRate.update('downloading', 0, Duration.zero);
        task.downloadRate.update('downloading', 84000000, const Duration(seconds: 10));
        await windowManager.setSize(compact ? const Size(850, 560) : const Size(1440, 900));
        final key = GlobalKey();
        await tester.pumpWidget(visualApp(
          key, LibraryPage(model: model, artwork: art), compact ? 1.5 : 1,
        ));
        await tester.pumpAndSettle();
        await tester.tapAndSettle(find.text(row.name));
        final ctx = tester.element(find.byType(LibraryPage));
        PatchHubApp.setThemeMode(ctx, dark ? ThemeMode.dark : ThemeMode.light);
        await tester.pumpAndSettle();
        final result = showDialog<String>(
          context: ctx,
          barrierDismissible: false,
          builder: (c) => MediaQuery(
            data: MediaQuery.of(c).copyWith(textScaler: TextScaler.linear(compact ? 1.5 : 1)),
            child: InstallDialog(
              model: model,
              task: task,
              game: compact ? '冲突的意志：长游戏名称与大字体布局检查' : '冲突的意志',
              patch: compact ? '冲突的意志 简体中文补丁与额外内容完整安装包' : '冲突的意志',
              artwork: artwork,
            ),
          ),
        );
        await tester.pump(const Duration(milliseconds: 400));

        Future<void> capture(String state) async {
          tester.element(find.byType(InstallDialog)).markNeedsBuild();
          await tester.pump(const Duration(milliseconds: 100));
          expect(tester.takeException(), isNull);
          final name = '${dark ? 'dark' : 'light'}-${compact ? 'compact' : 'normal'}-$state';
          if (output != null) {
            await capturePng(key, File('${output.path}/$name.png'));
          }
          captures.add(name);
        }

        await capture('download');
        expect(find.text('42%'), findsOneWidget);
        await tester.tap(find.byTooltip('取消安装'));
        await task.done;
        await tester.pumpAndSettle();
        await capture('cancelled');
        await tester.tapAndSettle(find.byTooltip('关闭结果'));
        await result;
        await tester.pumpWidget(const SizedBox.shrink());
        model.dispose();
      }
    }
    if (output != null) {
      await File('${output.path}/result.json').writeAsString(jsonEncode({'passed': true, 'screenshots': captures}));
    }
  });
}
