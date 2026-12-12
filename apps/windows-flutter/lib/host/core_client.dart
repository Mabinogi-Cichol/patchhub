import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'core_paths.dart';
import 'core_task.dart';
import 'protocol_models.dart';
import 'source_browser.dart';
export 'protocol_models.dart';

class _ServeSession {
  _ServeSession(this.process)
      : _lines = StreamIterator<String>(process.stdout.transform(utf8.decoder).transform(const LineSplitter())),
        _stderr = process.stderr.transform(utf8.decoder).join();
  final Process process;
  final StreamIterator<String> _lines;
  final Future<String> _stderr;
  bool _closed = false;

  Future<String> exchange(String line) async {
    process.stdin.writeln(line);
    await process.stdin.flush();
    if (await _lines.moveNext()) return _lines.current;
    _closed = true;
    final code = await process.exitCode;
    throw CoreError('core_process_failed', 'exit=$code\n${await _stderr}');
  }

  Future<void> close() async {
    if (_closed) return;
    _closed = true;
    try { await process.stdin.close(); } catch (_) {}
    await _lines.cancel();
    try { await process.exitCode.timeout(const Duration(seconds: 1)); } catch (_) { process.kill(); }
  }
}

class CoreClient {
  CoreClient(this.paths, this.protocol);
  final CorePaths paths;
  final WireProtocol protocol;
  final _calls = <Future<void>>{};
  final _reads = <CoreTask>{};
  _ServeSession? _session;
  Future<void> _serveQueue = Future<void>.value();
  Future<Map<String, dynamic>>? _capabilities;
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
    final session = _session;
    _session = null;
    _capabilities = null;
    await Future.wait([..._reads.toList().map((t) => t.cancel()), if (session != null) session.close()]);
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

  Future<Map<String, dynamic>> capabilities() => _capabilities ??= _tracked(() async {
    try {
      return await _invoke('get_capabilities', const {}) as Map<String, dynamic>;
    } catch (_) {
      _capabilities = null;
      rethrow;
    }
  });

  Future<Object?> _invoke(String method, Map<String, Object?> args) {
    final next = _serveQueue.then((_) => _exchange(method, args));
    _serveQueue = next.then((_) {}, onError: (_) {});
    return next;
  }

  Future<Object?> _exchange(String method, Map<String, Object?> args) async {
    final id = requestId();
    final payload = encodeRequest(id, method, args);
    final reused = _session != null;
    final session = _session ??= _ServeSession(await startProcess('serve'));
    try {
      final line = await session.exchange(payload);
      return protocol.response(jsonDecode(line), id, method);
    } catch (_) {
      if (identical(_session, session)) _session = null;
      await session.close();
      if (!reused) rethrow;
      final fresh = _session = _ServeSession(await startProcess('serve'));
      try {
        final line = await fresh.exchange(payload);
        return protocol.response(jsonDecode(line), id, method);
      } catch (_) {
        if (identical(_session, fresh)) _session = null;
        await fresh.close();
        rethrow;
      }
    }
  }
}
