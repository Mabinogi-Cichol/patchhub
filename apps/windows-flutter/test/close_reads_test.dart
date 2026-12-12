import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/source_tasks.dart';

import 'support/process_fixture_client.dart';

void main() {
  test('scan returns DTO and shutdown cancels pending reads while waiting for recovery write', () async {
    final okClient = ProcessFixtureClient('chunked');
    expect((await okClient.call('scan') as Map)['installs'], isNotEmpty);
    await okClient.waitForIdle();

    for (final method in const ['scan', 'project_instances', 'preview']) {
      final gate = Completer<void>();
      final client = ProcessFixtureClient('cancel_wait', gate: gate);
      final host = AppTasks(client);
      final rejected = expectLater(
        client.call(method),
        throwsA(isA<CoreError>().having((e) => e.code, 'code', 'task_cancelled')),
      );
      final closing = host.shutdown();
      await expectLater(
        client.call('list_sources'),
        throwsA(isA<CoreError>().having((e) => e.code, 'code', 'app_closing')),
      );
      gate.complete();
      await rejected;
      expect(await closing, isEmpty);
      host.resume();
      expect(await client.call('get_capabilities'), isA<Map>());
      host.dispose();
    }

    final gate = Completer<void>();
    final host = AppTasks(ProcessFixtureClient('chunked', gate: gate));
    final recovery = host.client.call('recover');
    var closed = false;
    final closing = host.shutdown().then((_) => closed = true);
    await Future<void>.delayed(Duration.zero);
    expect(closed, isFalse);
    gate.complete();
    expect(await recovery, isA<List>());
    await closing;
    expect(closed, isTrue);
    host.dispose();
  });
}
