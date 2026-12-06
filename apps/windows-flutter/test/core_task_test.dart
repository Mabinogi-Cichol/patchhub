import 'support/process_fixture_client.dart';

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_task.dart';
import 'package:patchhub_windows/host/source_tasks.dart';
import 'package:patchhub_windows/host/source_browser.dart';

class StreamingBrowserClient extends ProcessFixtureClient
    implements SourceBrowserSession {
  StreamingBrowserClient() : super('browser_stream');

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
    final method = request['method'] as String;
    methods.add(method);
    return {'text': method};
  }

  @override
  Future<void> close() async {
    closed = true;
  }
}

void main() {
  test(
    'a custom source exchanges two requests in one browser session',
    () async {
      final client = StreamingBrowserClient();
      final task = CoreTask.start(client, 'update_source', {
        'source_id': 'custom',
      });
      await task.done;
      expect(task.error, isNull);
      expect(client.methods, ['GET', 'POST']);
      expect(client.sessions, 1);
      expect(client.closed, isTrue);
    },
  );
  for (final method in ['match_games', 'rematch_game']) {
    test('$method can complete a Lua browser click', () async {
      final client = StreamingBrowserClient();
      final task = CoreTask.start(client, method, const {});
      await task.done;
      expect(task.error, isNull);
      expect(client.methods, ['GET', 'CLICK']);
      expect(client.sessions, 1);
      expect(client.closed, isTrue);
    });
  }

  for (final scenario in ['domain_error', 'domain_error_detail']) {
    test('real child error receipt seals task: $scenario', () async {
      final task = CoreTask.start(
        ProcessFixtureClient(scenario),
        'install_patch',
        {},
      );
      await task.done;
      expect(task.error?.code, 'invalid_core_response');
      expect(
        task.error?.detail,
        scenario == 'domain_error_detail' ? '完整错误\n下一行' : null,
      );
      expect(task.cancelRequested, isFalse);
      expect(task.diagnostics, contains('after_terminal'));
    });
  }
  final protocol = ProcessFixtureClient('chunked').protocol;
  final corpus = jsonDecode(
    File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync(),
  );
  for (final item in corpus['sequences'] as List) {
    test('sequence ${item['name']}', () {
      final sequence = EventSequence(protocol, 'fixture');
      for (var i = 0; i < (item['events'] as List).length; i++) {
        if (item['terminal_after'] == i) sequence.terminal = true;
        final value = item['events'][i] as Map<String, dynamic>;
        if (item['expected'][i] == 'error') {
          expect(() => sequence.accept(value), throwsA(isA<CoreError>()));
        } else {
          expect(sequence.accept(value), item['expected'][i] == 'accept');
        }
      }
    });
  }
  for (final scenario in [
    'chunked',
    'duplicate',
    'stderr',
    'late_noise',
    'terminal_nonzero',
  ]) {
    test('real child stream: $scenario', () async {
      final task = CoreTask.start(
        ProcessFixtureClient(scenario),
        'install_patch',
        {},
      );
      await task.done;
      expect(task.error, isNull);
      expect(task.result['state'], 'committed');
      expect(task.running, isFalse);
      if (scenario == 'chunked') {
        expect(task.lastEvent!['current_file'], '中文/补丁.dat');
      }
      if (scenario == 'duplicate') expect(task.lastEvent!['sequence'], 1);
      if (scenario == 'stderr') expect(task.diagnostics.length, 1024 * 1024);
      if (scenario == 'late_noise') {
        expect(task.diagnostics, contains('after_terminal'));
      }
      if (scenario == 'terminal_nonzero') {
        expect(task.diagnostics, contains('exit=7'));
      }
    });
  }
  test(
    'cancel before process start is retained, repeated cancel is one line',
    () async {
      final gate = Completer<void>();
      final task = CoreTask.start(
        ProcessFixtureClient('cancel_wait', gate: gate),
        'install_patch',
        {},
      );
      await task.cancel();
      await task.cancel();
      gate.complete();
      await task.done;
      expect(task.result['disposition'], 'cancelled');
      expect(task.error, isNull);
      expect(task.diagnostics, contains('cancel_count=1'));
    },
  );
  for (final scenario in [
    'gap',
    'wrong_event',
    'missing',
    'no_terminal',
    'unterminated',
  ]) {
    test('rejects $scenario and waits for child shutdown', () async {
      final task = CoreTask.start(
        ProcessFixtureClient(scenario),
        'install_patch',
        {},
      );
      await task.done;
      expect(task.error, isNotNull);
      expect(task.exitCode, isNotNull);
      if (scenario == 'gap' || scenario == 'wrong_event') {
        expect(task.diagnostics, contains('cancel_count=1'));
      }
    });
  }
  test(
    'source keys deduplicate while install keeps its own slot; shutdown waits',
    () async {
      final gate = Completer<void>();
      final host = AppTasks(ProcessFixtureClient('cancel_wait', gate: gate));
      final a = host.startSource('update_source', {'source_id': 'fixture'});
      expect(
        identical(
          a,
          host.startSource('update_source', {'source_id': 'fixture'}),
        ),
        isTrue,
      );
      final b = host.startSource('match_games', {});
      expect(
        identical(
          b,
          host.startSource('match_games', {
            'instances': ['other'],
          }),
        ),
        isTrue,
      );
      host.startSource('rematch_game', {'instance_id': 'one'});
      host.startSource('rematch_game', {'instance_id': 'two'});
      host.startInstall({});
      expect(host.active.length, 5);
      expect(() => host.startInstall({}), throwsA(isA<CoreError>()));
      final shutdown = host.shutdown();
      expect(
        () => host.startSource('match_games', {}),
        throwsA(isA<CoreError>()),
      );
      gate.complete();
      expect(await shutdown, isEmpty);
      expect(host.active, isEmpty);
      host.resume();
      final next = host.startSource('match_games', {});
      expect(identical(next, b), isFalse);
      await next.cancel();
      await next.done;
      host.dispose();
    },
  );
  test('cancel from first progress callback is not reentrant and keeps every event', () async {
    final task = CoreTask.start(
      ProcessFixtureClient('cancel_wait'),
      'install_patch',
      {},
    );
    final events = <Map<String, dynamic>>[];
    task.events.listen((event) {
      events.add(event);
      task.cancel();
    });
    await task.done;
    expect(events, hasLength(1));
    expect(task.result['disposition'], 'cancelled');
    expect(task.diagnostics, contains('cancel_count=1'));
  });
}
