import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'core_paths.dart';
import 'core_task.dart';
import 'protocol_models.dart';
import 'source_browser.dart';
export 'protocol_models.dart';

class CoreClient {
  CoreClient(this.paths, this.protocol);
  final CorePaths paths;
  final WireProtocol protocol;
  final _calls = <Future<void>>{};
  final _reads = <CoreTask>{};
  bool _closing = false;
  int _counter = 0;

  Future<Process> startProcess(String channel) => Process.start(paths.binary, [channel]);
  SourceBrowserSession openSourceBrowser(Future<void> cancelled) =>
      WebViewSourceBrowser(paths.stateDirectory, cancelled);
  void resume() => _closing = false;
  String requestId() => 'flutter-$pid-${DateTime.now().microsecondsSinceEpoch}-${_counter++}';

  String encodeRequest(String id, String method, Map<String, Object?> args) => jsonEncode({
    'protocol_version': 5, 'request_id': id, 'method': method, 'params': {...args, 'host': paths.host},
  });

  Future<void> cancelReads() async {
    _closing = true;
    await Future.wait(_reads.toList().map((t) => t.cancel()));
  }

  Future<T> _tracked<T>(Future<T> Function() action) async {
    final done = Completer<void>();
    _calls.add(done.future);
    try {
      return await action();
    } finally {
      _calls.remove(done.future);
      done.complete();
    }
  }

  Future<void> waitForIdle() async {
    while (_calls.isNotEmpty) {
      await Future.wait(_calls.toList());
    }
  }

  Future<Object?> call(String method, [Map<String, Object?> args = const {}]) => _tracked(() async {
    if (_closing) throw const CoreError('app_closing');
    if (const {'scan', 'project_instances', 'preview'}.contains(method)) {
      final task = CoreTask.start(this, method, args);
      _reads.add(task);
      try {
        await task.done;
        if (task.error != null) throw task.error!;
        if (task.cancelRequested) throw const CoreError('task_cancelled');
        return task.result;
      } finally {
        _reads.remove(task);
      }
    }
    if (method != 'get_capabilities') await capabilities();
    return _invoke(method, args);
  });

  Future<Map<String, dynamic>> capabilities() =>
      _tracked(() async => await _invoke('get_capabilities', const {}) as Map<String, dynamic>);

  Future<Object?> _invoke(String method, Map<String, Object?> args) async {
    final id = requestId();
    final process = await startProcess('serve');
    final output = process.stdout.transform(utf8.decoder).join();
    final diagnostic = process.stderr.transform(utf8.decoder).join();
    Object? writeError;
    try {
      process.stdin.writeln(encodeRequest(id, method, args));
      await process.stdin.close();
    } catch (e) {
      writeError = e;
    }
    final code = await process.exitCode;
    final stdout = await output, stderr = await diagnostic;
    if (writeError != null || code != 0) {
      throw CoreError('core_process_failed', 'exit=$code\n$stderr${writeError ?? ''}');
    }
    if (!stdout.endsWith('\n') || stdout.substring(0, stdout.length - 1).contains('\n')) {
      throw const CoreError('invalid_core_response');
    }
    return protocol.response(jsonDecode(stdout), id, method);
  }
}
