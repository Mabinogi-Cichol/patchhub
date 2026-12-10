import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_task.dart';
import 'package:patchhub_windows/host/download_rate.dart';
import 'package:patchhub_windows/host/source_browser.dart';
import 'package:patchhub_windows/host/source_tasks.dart';

import 'support/process_fixture_client.dart';

class _StreamingBrowserClient extends ProcessFixtureClient implements SourceBrowserSession {
  _StreamingBrowserClient() : super('browser_stream');
  final methods = <String>[];
  int sessions = 0;
  bool closed = false;
  @override
  SourceBrowserSession openSourceBrowser(Future<void> cancelled) {
    sessions++;
    return this;
  }
  @override
  Future<Map<String, dynamic>> request(Map<String, dynamic> request) async {
    final m = request['method'] as String;
    methods.add(m);
    return {'text': m};
  }
  @override
  Future<void> close() async => closed = true;
}

void main() {
  test('download rate tracks byte deltas, stalls, resets and stage changes', () {
    final rate = DownloadRate();
    for (final (stage, bytes, ms, expected) in const [
      ('connecting', 0, 0, null),
      ('downloading', 2000000, 10000, null),
      ('downloading', 5000000, 11500, 2000000),
      ('downloading', 5000000, 12000, 0),
      ('downloading', 0, 13000, null),
      ('downloading', 4000, 15000, 2000),
      ('validating', 4000, 16000, null),
      ('downloading', 5000, 17000, null),
    ]) {
      rate.update(stage, bytes, Duration(milliseconds: ms));
      expect(rate.bytesPerSecond, expected, reason: '$stage at ${ms}ms');
    }
  });
  for (final (method, expected) in const [
    ('update_source', ['GET', 'POST']),
    ('match_games', ['GET', 'CLICK']),
    ('rematch_game', ['GET', 'CLICK']),
  ]) {
    test('$method exchanges browser requests in one session', () async {
      final client = _StreamingBrowserClient();
      final task = CoreTask.start(client, method, {'source_id': 'custom'});
      await task.done;
      expect(task.error, isNull);
      expect(client.methods, expected);
      expect(client.sessions, 1);
      expect(client.closed, isTrue);
    });
  }

  for (final scenario in const ['domain_error', 'domain_error_detail']) {
    test('child error receipt seals task: $scenario', () async {
      final task = CoreTask.start(ProcessFixtureClient(scenario), 'install_patch', {});
      await task.done;
      expect(task.error?.code, 'invalid_core_response');
      expect(task.error?.detail, scenario == 'domain_error_detail' ? '完整错误\n下一行' : null);
      expect(task.cancelRequested, isFalse);
      expect(task.diagnostics, contains('after_terminal'));
    });
  }

  final protocol = ProcessFixtureClient('chunked').protocol;
  final corpus = jsonDecode(File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync());
  for (final item in corpus['sequences'] as List) {
    test('sequence ${item['name']}', () {
      final seq = EventSequence(protocol, 'fixture');
      for (var i = 0; i < (item['events'] as List).length; i++) {
        if (item['terminal_after'] == i) seq.terminal = true;
        final v = item['events'][i] as Map<String, dynamic>;
        item['expected'][i] == 'error'
            ? expect(() => seq.accept(v), throwsA(isA<CoreError>()))
            : expect(seq.accept(v), item['expected'][i] == 'accept');
      }
    });
  }

  for (final scenario in const ['chunked', 'duplicate', 'stderr', 'late_noise', 'terminal_nonzero']) {
    test('child stream: $scenario', () async {
      final task = CoreTask.start(ProcessFixtureClient(scenario), 'install_patch', {});
      await task.done;
      expect(task.error, isNull);
      expect(task.result['state'], 'committed');
      if (scenario == 'chunked') expect(task.lastEvent!['current_file'], '中文/补丁.dat');
      if (scenario == 'terminal_nonzero') expect(task.diagnostics, contains('exit=7'));
    });
  }

  for (final scenario in const ['gap', 'wrong_event', 'no_terminal', 'unterminated', 'missing']) {
    test('rejects malformed stream: $scenario', () async {
      final task = CoreTask.start(ProcessFixtureClient(scenario), 'install_patch', {});
      await task.done;
      expect(task.error, isNotNull);
      expect(task.running, isFalse);
    });
  }

  test('cancel before start is retained once, and AppTasks deduplicates source keys', () async {
    final gate = Completer<void>();
    final host = AppTasks(ProcessFixtureClient('cancel_wait', gate: gate));
    final s1 = host.startSource('update_source', {'source_id': 'a'});
    final s2 = host.startSource('update_source', {'source_id': 'a'});
    expect(identical(s1, s2), isTrue);
    final inst = host.startInstall({});
    expect(() => host.startInstall({}), throwsA(isA<CoreError>()));
    await Future.wait([s1.cancel(), s1.cancel(), inst.cancel()]);
    gate.complete();
    final notices = await host.shutdown();
    expect(notices, isEmpty);
    expect(inst.diagnostics, contains('cancel_count=1'));
    host.dispose();
  });
}
