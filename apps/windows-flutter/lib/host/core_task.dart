import 'dart:async';
import 'dart:convert';
import 'dart:io';

import '../i18n/app_i18n.dart';

import 'core_client.dart';
import 'download_rate.dart';
import 'source_browser.dart';

class EventSequence {
  EventSequence(this.protocol, this.requestId);
  final WireProtocol protocol;
  final String requestId;
  int next = 0;
  bool terminal = false;

  bool accept(Map<String, dynamic> event) {
    protocol.event(event, requestId);
    if (terminal) return false;
    final sequence = event['sequence'] as int;
    if (sequence < next) return false;
    if (sequence != next) throw const CoreError('invalid_core_response');
    next++;
    return true;
  }
}

/// One CLI lifecycle. Malformed output closes stdin (EOF cancellation) and drains until exit.
class CoreTask {
  CoreTask.start(this.client, this.method, this.arguments) : requestId = client.requestId() {
    unawaited(_run());
  }
  final CoreClient client;
  final String method;
  final Map<String, Object?> arguments;
  final String requestId;
  final _changes = StreamController<void>.broadcast();
  final _events = StreamController<Map<String, dynamic>>.broadcast();
  final _finished = Completer<void>();
  final _browserCancelled = Completer<void>();
  final downloadRate = DownloadRate();
  final _progressClock = Stopwatch()..start();

  Stream<Map<String, dynamic>> get events => _events.stream;
  Stream<void> get changes => _changes.stream;
  Future<void> get done => _finished.future;

  bool running = true, cancelRequested = false;
  bool _cancelSent = false, _requestWritten = false, _controlClosed = false;
  SourceBrowserSession? _browser;
  Process? _process;
  Map<String, dynamic>? progress, lastEvent;
  dynamic result;
  CoreError? error, controlError;
  String diagnostics = '';
  int? exitCode;

  void _notify() => _changes.add(null);

  Future<void> cancel() async {
    if (!running || cancelRequested) return;
    cancelRequested = true;
    if (!_browserCancelled.isCompleted) _browserCancelled.complete();
    _notify();
    if (_requestWritten) await _sendCancel();
  }

  Future<void> _sendCancel() async {
    if (_cancelSent || _controlClosed || _process == null) return;
    _cancelSent = true;
    try {
      _process!.stdin.writeln('cancel');
      await _process!.stdin.flush();
    } catch (failure) {
      controlError = CoreError('control_write_failed', '$failure');
      _notify();
      await _closeControl();
    }
  }

  Future<void> _closeControl() async {
    if (_controlClosed || _process == null) return;
    _controlClosed = true;
    try {
      await _process!.stdin.close();
    } catch (failure) {
      controlError = CoreError('control_write_failed', '${controlError?.detail ?? ''}\n$failure');
      _notify();
    }
  }

  Future<void> _cancelAndClose() async {
    cancelRequested = true;
    await _sendCancel();
    await _closeControl();
  }

  bool _allowed(String event) => switch (method) {
    'install_patch' || 'scan' || 'project_instances' || 'preview' => event == 'install_progress',
    'update_source' => const {
      'source_progress', 'source_update', 'match_progress', 'match_update',
    }.contains(event),
    'match_games' || 'rematch_game' => event == 'match_progress' || event == 'match_update',
    _ => false,
  };

  Future<void> _run() async {
    try {
      await _invoke(arguments, requestId);
    } catch (failure) {
      error = failure is CoreError ? failure : CoreError('source_browser_failed', '$failure');
    } finally {
      await _closeControl();
      if (!_browserCancelled.isCompleted) _browserCancelled.complete();
      try {
        await _browser?.close();
      } catch (failure) {
        diagnostics += '\nsource_browser_close_failed: $failure';
      }
      running = false;
      _notify();
      _finished.complete();
      await _changes.close();
      await _events.close();
    }
  }

  Future<void> _handleBrowserRequest(Map<String, dynamic> request) async {
    if (!const {'update_source', 'match_games', 'rematch_game'}.contains(method)) {
      throw const CoreError('invalid_core_response');
    }
    Map<String, dynamic> reply;
    try {
      final browser = _browser ??= client.openSourceBrowser(_browserCancelled.future);
      reply = {'browser_response': await browser.request(request)};
    } catch (failure) {
      diagnostics += '\nsource_browser ${request['method']}: $failure';
      reply = {'browser_error': failure is CoreError ? failure.code : '$failure'};
    }
    if (!cancelRequested && !_controlClosed) {
      _process!.stdin.writeln(jsonEncode(reply));
      await _process!.stdin.flush();
    }
  }

  Future<void> _invoke(Map<String, Object?> params, String wireId) async {
    _process = null;
    _requestWritten = _cancelSent = _controlClosed = false;
    result = error = null;
    Future<void>? readOutput, readErrors;
    var receivedTerminal = false;
    CoreError? rejected;
    try {
      await client.capabilities();
      final process = _process = await client.startProcess('serve-task');
      final sequence = EventSequence(client.protocol, wireId);
      readErrors = process.stderr.transform(utf8.decoder).join().then(
        (v) => diagnostics += v,
        onError: (Object f) => rejected ??= CoreError('core_process_failed', '$f'),
      );
      readOutput = (() async {
        var pending = '';
        try {
          await for (final chunk in process.stdout.transform(utf8.decoder)) {
            pending += chunk;
            for (int nl; (nl = pending.indexOf('\n')) != -1;) {
              final line = pending.substring(0, nl);
              pending = pending.substring(nl + 1);
              if (rejected != null) continue;
              try {
                if (receivedTerminal) {
                  try {
                    final tail = jsonDecode(line);
                    if (tail is! Map || !tail.containsKey('event')) {
                      diagnostics += '\ninvalid_core_response_after_terminal';
                    }
                  } catch (_) {
                    diagnostics += '\ninvalid_core_response_after_terminal';
                  }
                  continue;
                }
                final value = jsonDecode(line);
                if (value is Map<String, dynamic> && value.containsKey('browser_request')) {
                  await _handleBrowserRequest(
                    Map<String, dynamic>.from(value['browser_request'] as Map),
                  );
                } else if (value is Map<String, dynamic> && value.containsKey('event')) {
                  if (!sequence.accept(value)) continue;
                  final ev = value['event'] as String;
                  if (!_allowed(ev)) throw const CoreError('invalid_core_response');
                  if (ev == 'install_progress') {
                    downloadRate.update(
                      value['stage'] as String,
                      value['bytes_done'] as int,
                      _progressClock.elapsed,
                    );
                  }
                  lastEvent = value;
                  _events.add(value);
                  if (ev.endsWith('_progress')) progress = value;
                  _notify();
                } else {
                  try {
                    result = client.protocol.response(value, wireId, method);
                  } on CoreError catch (failure) {
                    if (WireProtocol.isErrorResponse(value, wireId)) {
                      error = failure;
                    } else {
                      rethrow;
                    }
                  }
                  receivedTerminal = sequence.terminal = true;
                  await _closeControl();
                  _notify();
                }
              } catch (failure) {
                rejected = failure is CoreError
                    ? failure
                    : CoreError('invalid_core_response', '$failure');
                await _cancelAndClose();
                _notify();
              }
            }
          }
          if (!receivedTerminal) await _cancelAndClose();
          if (pending.isNotEmpty && !receivedTerminal) {
            rejected ??= const CoreError('invalid_core_response');
          }
        } catch (failure) {
          rejected ??= CoreError('invalid_core_response', '$failure');
          await _cancelAndClose();
        }
      })();
      try {
        process.stdin.writeln(client.encodeRequest(wireId, method, params));
        await process.stdin.flush();
        _requestWritten = true;
        if (cancelRequested) await _sendCancel();
      } catch (failure) {
        rejected ??= CoreError('core_process_failed', '$failure');
        await _closeControl();
      }
      exitCode = await process.exitCode;
      await readOutput;
      await readErrors;
      if (rejected != null) {
        error = rejected;
      } else if (!receivedTerminal) {
        error = CoreError('core_process_failed', tr('windows.desktop.taskNoTerminalState', {'exitCode': exitCode, 'diagnostics': diagnostics}));
      } else if (exitCode != 0) {
        diagnostics += '\ncore_process_failed_after_terminal: exit=$exitCode';
      }
    } catch (failure) {
      error = failure is CoreError ? failure : CoreError('core_process_failed', '$failure');
      await _closeControl();
      if (_process != null) exitCode = await _process!.exitCode;
      if (readOutput != null) await readOutput;
      if (readErrors != null) await readErrors;
    }
  }
}
