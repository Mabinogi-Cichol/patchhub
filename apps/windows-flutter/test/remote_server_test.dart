import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/test_harness.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test('RemoteServer validates address, prevents concurrent start, and forwards control commands', () async {
    final sent = <Map<String, Object?>>[];
    final model = AppModel(
      StubCoreClient(stateDirectory: '/tmp/state'),
      remoteTransport: (cmd) async {
        sent.add(cmd);
        return switch (cmd['cmd']) {
          'start' => {'enabled': true, 'url': 'http://127.0.0.1:47625', 'access_key': '654321'},
          'stop' => {'enabled': false, 'url': null, 'access_key': null},
          _ => {'ok': true},
        };
      },
    );
    final server = model.remote;
    addTearDown(() async {
      await server.stop();
      model.dispose();
    });

    await expectLater(server.start('0.0.0.0'), throwsA(isA<CoreError>().having((e) => e.code, 'code', 'invalid_address')));
    await expectLater(server.start('::1'), throwsA(isA<CoreError>().having((e) => e.code, 'code', 'invalid_address')));
    await expectLater(server.start('224.0.0.1'), throwsA(isA<CoreError>().having((e) => e.code, 'code', 'invalid_address')));

    await server.start('127.0.0.1', port: 0);
    expect(server.enabled, isTrue);
    expect(server.url, 'http://127.0.0.1:47625');
    expect(server.accessKey, '654321');
    expect(sent.any((c) => c['cmd'] == 'start' && c['address'] == '127.0.0.1' && c['port'] == 0), isTrue);

    await expectLater(server.start('127.0.0.1'), throwsA(isA<CoreError>().having((e) => e.code, 'code', 'remote_busy')));

    await server.recoverUploads();
    expect(sent.any((c) => c['cmd'] == 'recover_uploads' && c['state_dir'] == '/tmp/state'), isTrue);

    await server.stop();
    expect(server.enabled, isFalse);
    expect(server.url, isNull);
    expect(server.accessKey, isNull);
    expect(sent.any((c) => c['cmd'] == 'stop'), isTrue);
  });
}
