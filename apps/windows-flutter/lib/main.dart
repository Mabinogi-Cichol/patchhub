import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:window_manager/window_manager.dart';

import 'app.dart';
import 'host/app_lifecycle.dart';
import 'host/app_update.dart';
import 'host/core_client.dart';
import 'host/core_paths.dart';
import 'host/source_tasks.dart';
import 'models/app_model.dart';
import 'pages/app_update_panel.dart';
import 'pages/library_page.dart';
import 'presentation/desktop_toolbar.dart';

Future<void> main(List<String> arguments) async {
  WidgetsFlutterBinding.ensureInitialized();
  await windowManager.ensureInitialized();
  final directory = File(Platform.resolvedExecutable).parent;
  final isProbe = arguments.contains('--update-probe');
  if (!isProbe) {
    final maintenance = File('${directory.path}/.patchhub-maintenance.lock');
    if (await maintenance.exists()) {
      try {
        await (await maintenance.open(mode: FileMode.append)).close();
      } on FileSystemException {
        stderr.writeln('应用正在更新或卸载，请稍后重试。');
        exit(1);
      }
    }
    final marker = File('${directory.path}/.patchhub-update.json');
    if (await marker.exists()) {
      final tx = jsonDecode(await marker.readAsString()) as Map;
      await Process.start('powershell.exe', [
        '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', '${tx['work']}/windows-update.ps1',
        '-Mode', 'Recover', '-Target', directory.path, '-ParentId', '$pid',
      ], mode: ProcessStartMode.detached);
      exit(0);
    }
  }
  if (arguments.length == 2 && arguments[0] == '--update-probe') {
    try {
      final req = jsonDecode(await File(arguments[1]).readAsString()) as Map;
      final meta = jsonDecode(await File('${directory.path}/app-version.json').readAsString()) as Map;
      if (req['target'] != directory.path || req['version'] != meta['version']) {
        throw StateError('更新目标不匹配');
      }
      await CoreClient(CorePaths.resolve(), const WireProtocol()).capabilities();
      runApp(const PatchHubApp(home: Scaffold(body: Center(child: Text('正在确认更新…')))));
      await WidgetsBinding.instance.endOfFrame;
      final work = req['work'] as String;
      await File('$work/ready.json').writeAsString(jsonEncode({'pid': pid, 'version': meta['version']}), flush: true);
      while (!await File('$work/commit.json').exists()) {
        if (await File('$work/abort.json').exists()) exit(1);
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      await File('$work/ack.json').writeAsString('{}', flush: true);
    } catch (e) {
      stderr.writeln(e);
      exit(1);
    }
  }

  AppTasks? tasks;
  AppModel? model;
  Widget home;
  try {
    model = AppModel(CoreClient(CorePaths.resolve(), const WireProtocol()));
    tasks = model.tasks;
    home = LibraryPage(model: model);
  } catch (error) {
    home = Scaffold(
      appBar: const PreferredSize(preferredSize: Size.fromHeight(52), child: DesktopToolbar(actions: [])),
      body: Center(child: Padding(padding: const EdgeInsets.all(24), child: SelectableText('$error'))),
    );
  }
  final lifecycle = AppLifecycle(
    tasks: tasks,
    onReturnToApp: model?.refresh,
    beforeClose: model?.remote.stop,
    afterTasksClosed: model?.remote.waitForInstallCleanup,
  );
  await lifecycle.initialize();
  final metadataFile = File('${directory.path}/app-version.json');
  final version = await metadataFile.exists()
      ? (jsonDecode(await metadataFile.readAsString()) as Map)['version'] as String
      : 'development';
  final updateHome = AppUpdatePanel(
    update: AppUpdate(
      directory: directory,
      current: version,
      stateFile: File('${Platform.environment['APPDATA']}/PatchHub/updates/state.json'),
    ),
    lifecycle: lifecycle,
    child: home,
  );
  windowManager.waitUntilReadyToShow(
    const WindowOptions(
      size: Size(1180, 760),
      minimumSize: Size(850, 560),
      center: true,
      title: 'PatchHub',
      titleBarStyle: TitleBarStyle.hidden,
      windowButtonVisibility: false,
    ),
    () async {
      await windowManager.show();
      await windowManager.focus();
    },
  );
  runApp(
    PatchHubApp(
      onClose: lifecycle.onWindowClose,
      home: ListenableBuilder(
        listenable: Listenable.merge([lifecycle, ?tasks]),
        builder: (_, _) {
          Widget? overlay;
          if (lifecycle.error != null || lifecycle.closing) {
            overlay = Scaffold(
              body: Center(
                child: Padding(
                  padding: const EdgeInsets.all(24),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: lifecycle.error != null
                        ? [
                            const Text('任务已结束，退出前请查看以下信息'),
                            const SizedBox(height: 12),
                            SelectableText('${lifecycle.error}'),
                            const SizedBox(height: 16),
                            Wrap(
                              spacing: 12,
                              children: [
                                OutlinedButton(onPressed: lifecycle.returnToApp, child: const Text('返回应用')),
                                if (lifecycle.readyToExit)
                                  FilledButton(onPressed: lifecycle.finishExit, child: const Text('关闭应用')),
                              ],
                            ),
                          ]
                        : [
                            const CircularProgressIndicator(),
                            const SizedBox(height: 20),
                            const Text('正在取消任务并处理已修改文件，请等待实际结果…'),
                            if (tasks != null)
                              for (final t in tasks.active)
                                if (t.controlError != null) SelectableText('${t.controlError}'),
                          ],
                  ),
                ),
              ),
            );
          }
          return Stack(
            children: [
              ExcludeFocus(excluding: overlay != null, child: AbsorbPointer(absorbing: overlay != null, child: updateHome)),
              if (overlay != null) Positioned.fill(child: overlay),
            ],
          );
        },
      ),
    ),
  );
}
