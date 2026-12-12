import 'dart:async';

import 'package:flutter/foundation.dart';

import 'core_client.dart';
import 'core_task.dart';

class AppTasks extends ChangeNotifier {
  AppTasks(this.client);
  final CoreClient client;
  final Map<String, CoreTask> sources = {};
  CoreTask? installation;
  bool closing = false;

  Iterable<CoreTask> get active sync* {
    if (installation case final t? when t.running) yield t;
    yield* sources.values.where((t) => t.running);
  }

  CoreTask startSource(String method, Map<String, Object?> arguments) {
    if (closing) throw const CoreError('app_closing');
    final key = switch (method) {
      'update_source' => 'update_source:${arguments['source_id']}',
      'match_games' => 'match_games:match',
      'rematch_game' when arguments['instance_id'] != null => 'rematch_game:instance:${arguments['instance_id']}',
      'rematch_game' when arguments['appid'] != null => 'rematch_game:appid:${arguments['appid']}',
      _ => throw const CoreError('invalid_request'),
    };
    if (sources[key] case final existing? when existing.running) return existing;
    return sources[key] = _track(CoreTask.start(client, method, arguments));
  }

  CoreTask startInstall(Map<String, Object?> arguments) {
    if (closing) throw const CoreError('app_closing');
    if (installation?.running == true) throw const CoreError('install_in_progress');
    return installation = _track(CoreTask.start(client, 'install_patch', arguments));
  }

  CoreTask _track(CoreTask task) {
    task.changes.listen((_) => notifyListeners());
    notifyListeners();
    return task;
  }

  Future<List<String>> shutdown() async {
    closing = true;
    notifyListeners();
    final tasks = active.toList();
    await Future.wait([client.cancelReads(), ...tasks.map((t) => t.cancel())]);
    await Future.wait(tasks.map((t) => t.done));
    await client.waitForIdle();
    return [
      for (final t in tasks) ...[
        if (t.controlError != null) '${t.method}：${t.controlError}',
        if (t.error != null && !const {'cancelled', 'task_cancelled', 'download_cancelled'}.contains(t.error!.code))
          '${t.method}：${t.error}',
        if (t.result is Map && t.result['state'] == 'failed')
          '安装未完成：${t.result['error'] ?? t.result['cause']}；请查看操作记录${t.result['direct'] == true && t.result['has_replacements'] == true ? '，直接安装可能留下不完整文件' : ''}',
        if (t.result is Map && t.result['state'] == 'needs_recovery') '安装仍需恢复：${t.result['transaction_id']}',
      ],
    ];
  }

  void resume() {
    client.resume();
    closing = false;
    notifyListeners();
  }
}
