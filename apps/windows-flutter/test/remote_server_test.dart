import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/remote_server.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/process_fixture_client.dart';

class RemoteClient extends ProcessFixtureClient {
  RemoteClient(super.scenario, [this.stateDirectory = '']);
  final String stateDirectory;
  @override
  CorePaths get paths => CorePaths(binary: '', stateDirectory: stateDirectory);

  final games = <Map<String, Object?>>[
    for (final library in ['library-a', 'library-b', 'missing'])
      {
        'game': {
          'instance_id': '42|$library|$library/common/example',
          'appid': 42,
          'name': 'Example',
          'localized_name': '测试游戏',
          'availability': library == 'missing'
              ? 'missing_directory'
              : 'installed',
          'library_path': library,
        },
        'patch_installed': false,
        'patches': <Object>[],
      },
  ];
  int revision = 1;
  int activeWrites = 0;
  int maxWrites = 0;
  final mutations = <String>[];
  final artworkRequests = <Object?>[];
  final updateTargetRequests = <Object?>[];
  List<String> updateTargets = ['publisher'];
  final sources = <Map<String, dynamic>>[
    {'id': 'publisher', 'role': 'publisher', 'enabled': true, 'name': '索引'},
    {
      'id': 'fallback',
      'role': 'fallback_indexer',
      'enabled': true,
      'name': '补查',
    },
    {'id': 'disabled', 'role': 'publisher', 'enabled': false, 'name': '停用'},
  ];

  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'scan') {
      return {
        'pending_match_instances': <String>[],
        'installs': games,
        'diagnostics': <Object>[],
      };
    }
    if (method == 'steam_library_artwork') {
      artworkRequests.add(args['appids']);
      return {
        'posters': {
          '42': {'mime': 'image/png', 'base64': 'AA=='},
        },
      };
    }
    if (method == 'source_update_targets') {
      updateTargetRequests.add(args['active_source_ids']);
      return {'source_ids': updateTargets};
    }
    if (method == 'list_transactions') return <Object>[];
    if (method == 'list_sources') {
      return {
        'settings_revision': revision,
        'automatic_updates': {'on_open': [], 'periodic': []},
        'sources': sources.map((source) => {...source}).toList(),
      };
    }
    if (method == 'get_script_source') {
      return {
        'source_id': args['source_id'],
        'api_version': 1,
        'code': 'return {}',
      };
    }
    if (method == 'get_script_source_prompt') return {'prompt': '提示词'};
    mutations.add(method);
    activeWrites++;
    if (activeWrites > maxWrites) maxWrites = activeWrites;
    await Future<void>.delayed(const Duration(milliseconds: 5));
    try {
      if (args['code'] == 'bad') throw const CoreError('invalid_lua', 'Lua 错误');
      if (method == 'import_script_source') {
        return {
          'settings_revision': ++revision,
          'rule': {
            'id': args['source_id'] ?? 'imported',
            'role': 'fallback_indexer',
            'enabled': true,
          },
        };
      }
      if (method == 'remove_source') {
        sources.removeWhere((source) => source['id'] == args['source_id']);
      } else {
        final source = sources.firstWhere(
          (source) => source['id'] == args['source_id'],
        );
        for (final key in ['enabled', 'name', 'interval_hours']) {
          if (args.containsKey(key)) source[key] = args[key];
        }
      }
      return {'settings_revision': ++revision};
    } finally {
      activeWrites--;
    }
  }
}

void main() {
  late RemoteClient client;
  late AppModel model;
  late RemoteServer remote;
  late HttpClient http;
  late Directory state;
  const submission = '11111111-2222-4333-8444-555555555555';
  Directory uploads() => Directory('${state.path}/host-v3/remote-uploads');

  Future<({int status, dynamic body})> request(
    String method,
    String path, {
    Object? body,
    String? key,
    bool authenticated = true,
    String? origin,
    bool includeOrigin = true,
    String? host,
    String? patchFormat,
  }) async {
    final req = await http.openUrl(method, Uri.parse('${remote.url}$path'));
    if (authenticated) {
      req.headers.set(
        HttpHeaders.authorizationHeader,
        'Bearer ${key ?? remote.accessKey}',
      );
    }
    if (includeOrigin && method != 'GET') {
      req.headers.set('Origin', origin ?? remote.url!);
    }
    if (host != null) req.headers.set(HttpHeaders.hostHeader, host);
    if (patchFormat != null) {
      final bytes = body! as List<int>;
      req.headers
        ..contentType = ContentType.binary
        ..set('X-Patch-Format', patchFormat)
        ..set('X-Submission-Id', submission);
      req.contentLength = bytes.length;
      req.add(bytes);
    } else if (body != null) {
      req.headers.contentType = ContentType.json;
      req.write(jsonEncode(body));
    }
    final response = await req.close();
    final text = await utf8.decoder.bind(response).join();
    return (
      status: response.statusCode,
      body: response.headers.contentType?.mimeType == 'application/json'
          ? jsonDecode(text)
          : text,
    );
  }

  setUp(() async {
    state = await Directory.systemTemp.createTemp('patchhub-remote-test-');
    client = RemoteClient('normal', state.path);
    model = AppModel(client);
    remote = RemoteServer(
      model,
      loadAsset: (name) async => Uint8List.fromList(utf8.encode('asset:$name')),
    );
    http = HttpClient();
    await remote.start('127.0.0.1', port: 0);
  });

  tearDown(() async {
    http.close(force: true);
    await remote.stop();
    remote.dispose();
    await model.tasks.shutdown();
    await Future<void>.delayed(Duration.zero);
    model.dispose();
    await state.delete(recursive: true);
  });

  test(
    'game IDs distinguish installed instances and survive list refresh',
    () async {
      final result = await request('GET', '/api/games');
      final games = result.body['games'] as List;
      expect(result.status, 200);
      expect(games.map((row) => row['game_id']).toSet(), hasLength(2));
      expect(games.map((row) => row['library']), ['library-a', 'library-b']);
      expect(games.every((row) => row['name'] == '测试游戏'), true);
      expect(games.every((row) => !row.containsKey('instance_id')), true);
      expect((await request('GET', '/api/games')).body, result.body);
      client.games.removeAt(0);
      expect((await request('GET', '/api/games')).body['games'], [
        {'game_id': games.last['game_id'], 'appid': 42, 'name': '测试游戏'},
      ]);
    },
  );

  test('upload starts the shared task and removes its staged file', () async {
    final games = (await request('GET', '/api/games')).body['games'] as List;
    final game = games.last;
    final path = '/api/games/${game['game_id']}/installations';
    expect(
      (await request(
        'POST',
        path,
        patchFormat: 'zip',
        body: <int>[1],
        origin: 'http://other.local',
      )).status,
      403,
    );
    expect(
      (await request(
        'POST',
        '/api/games/unknown/installations',
        patchFormat: 'zip',
        body: <int>[1],
      )).status,
      404,
    );
    expect(
      (await request('POST', path, patchFormat: 'zip', body: <int>[])).status,
      400,
    );
    expect(
      (await request(
        'GET',
        '/api/games/installations/current',
      )).body['installation']['state'],
      'upload_failed',
    );
    expect(model.tasks.installation, isNull);
    final result = await request(
      'POST',
      path,
      patchFormat: 'zip',
      body: <int>[5, 6],
    );
    expect(result.status, 202);
    final task = model.tasks.installation!;
    expect(
      task.arguments['instance_id'],
      client.games[1]['game'] is Map
          ? (client.games[1]['game'] as Map)['instance_id']
          : null,
    );
    final upload = task.arguments['local_archive'] as Map;
    expect(upload['format'], 'zip');
    expect(upload['upload_id'], matches(r'^[0-9a-f-]{36}$'));
    expect(task.arguments['operation'], 'overwrite');
    expect(task.arguments['cleanup_policy'], 'disabled');
    expect(
      (await File('${uploads().path}/${upload['upload_id']}.zip')
          .readAsBytes()),
      [5, 6],
    );
    final taskId = result.body['task_id'];
    expect(
      (await request(
        'GET',
        '/api/games/installations/current',
      )).body['installation'],
      {
        'submission_id': submission,
        'game': game,
        'format': 'zip',
        'state': 'started',
        'task_id': taskId,
      },
    );
    await task.done;
    expect(
      (await request(
        'GET',
        '/api/tasks/$taskId',
      )).body['result']['disposition'],
      'completed',
    );
    await remote.waitForInstallCleanup();
    expect(await uploads().list().toList(), isEmpty);
    await remote.stop();
    await remote.start('127.0.0.1', port: 0);
    expect((await request('GET', '/api/tasks/$taskId')).status, 404);
  });

  test(
    'a stalled upload uses one slot and stopping Remote discards it',
    () async {
      final game =
          ((await request('GET', '/api/games')).body['games'] as List).first;
      final url = Uri.parse(remote.url!);
      final path = '/api/games/${game['game_id']}/installations';
      final socket = await Socket.connect(url.host, url.port);
      socket.listen((_) {}, onError: (Object _) {});
      try {
        socket.write(
          'POST $path HTTP/1.1\r\nHost: ${url.authority}\r\n'
          'Authorization: Bearer ${remote.accessKey}\r\nOrigin: $url\r\n'
          'Content-Type: application/octet-stream\r\nX-Patch-Format: exe\r\n'
          'X-Submission-Id: $submission\r\nContent-Length: 10\r\n\r\nMZ',
        );
        await socket.flush();
        while ((await request(
              'GET',
              '/api/games/installations/current',
            )).body['installation'] ==
            null) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(
          (await request(
            'POST',
            path,
            patchFormat: 'zip',
            body: <int>[1],
          )).status,
          409,
        );
        await remote.stop().timeout(const Duration(seconds: 2));
        expect(model.tasks.installation, isNull);
        expect(await uploads().list().toList(), isEmpty);
      } finally {
        socket.destroy();
      }
    },
  );

  test('static pages contain no key; all API reads require the session key and exact host', () async {
    final page = await request('GET', '/', authenticated: false);
    expect(page.status, 200);
    expect(page.body, 'asset:index.html');
    expect(
      (await request('GET', '/api/sources', authenticated: false)).status,
      401,
    );
    expect(
      (await request('GET', '/api/script-prompt', key: 'wrong')).status,
      401,
    );
    expect(
      (await request('GET', '/api/sources', host: 'other.local')).status,
      403,
    );
    expect(
      (await request('GET', '/api/sources')).body['sources'],
      hasLength(3),
    );
    expect((await request('GET', '/api/script-prompt')).body['prompt'], '提示词');
    expect(
      (await request('GET', '/api/sources/fallback/script')).body['code'],
      'return {}',
    );
    expect((await request('GET', '/api/arbitrary-rpc')).status, 404);
    expect((await request('GET', '/not-a-bundled-file')).status, 404);
  });

  test(
    'mutations reject cross-origin and missing Origin before invoking core',
    () async {
      for (final origin in ['http://other.local', 'null']) {
        expect(
          (await request(
            'POST',
            '/api/sources',
            body: {'code': 'return {}'},
            origin: origin,
          )).status,
          403,
        );
      }
      expect(
        (await request(
          'POST',
          '/api/sources',
          body: {'code': 'return {}'},
          includeOrigin: false,
        )).status,
        403,
      );
      expect(client.mutations, isEmpty);
    },
  );

  test('source operations reuse model and preserve domain errors', () async {
    final imported = await request(
      'POST',
      '/api/sources',
      body: {'code': 'return {}'},
    );
    expect(imported.status, 200);
    expect(imported.body['rule']['id'], 'imported');
    expect(
      (await request(
        'PUT',
        '/api/sources/fallback/script',
        body: {'code': 'return {}'},
      )).body['rule']['id'],
      'fallback',
    );
    expect(
      (await request(
        'PUT',
        '/api/sources/fallback/name',
        body: {'name': '新名称'},
      )).status,
      200,
    );
    expect(
      (await request(
        'PUT',
        '/api/sources/fallback/enabled',
        body: {'enabled': false},
      )).status,
      200,
    );
    expect(
      (await request(
        'PUT',
        '/api/sources/publisher/interval',
        body: {'interval_hours': 12},
      )).status,
      200,
    );
    expect(
      model.sources.firstWhere((source) => source['id'] == 'fallback')['name'],
      '新名称',
    );
    expect(
      model.sources.firstWhere(
        (source) => source['id'] == 'fallback',
      )['enabled'],
      false,
    );
    final invalid = await request(
      'POST',
      '/api/sources',
      body: {'code': 'bad'},
    );
    expect(invalid.status, 422);
    expect(invalid.body, {'code': 'invalid_lua', 'detail': 'Lua 错误'});
    expect(
      (await request(
        'PUT',
        '/api/sources/fallback/enabled',
        body: {'enabled': 'yes'},
      )).status,
      400,
    );
    expect((await request('DELETE', '/api/sources/fallback')).status, 200);
    expect(
      model.sources.where((source) => source['id'] == 'fallback'),
      isEmpty,
    );
  });

  test(
    'local and remote writes share serialization and refresh revisions',
    () async {
      await Future.wait([
        model.mutate('set_source_enabled', {
          'source_id': 'fallback',
          'enabled': false,
        }),
        request('PUT', '/api/sources/publisher/name', body: {'name': '远程名称'}),
        request(
          'PUT',
          '/api/sources/disabled/interval',
          body: {'interval_hours': 7},
        ),
      ]);
      expect(client.maxWrites, 1);
      expect(model.settingsRevision, 4);
      expect(
        model.sources.firstWhere(
          (source) => source['id'] == 'publisher',
        )['name'],
        '远程名称',
      );
      expect(
        model.sources.firstWhere(
          (source) => source['id'] == 'fallback',
        )['enabled'],
        false,
      );
    },
  );

  test('update-all uses Core targets and exposes host task progress', () async {
    final result = await request('POST', '/api/updates', body: {'force': true});
    expect(result.status, 200);
    expect(client.updateTargetRequests, [<String>[]]);
    final ids = result.body['task_ids'] as List;
    expect(ids, hasLength(1));
    final task = model.tasks.sources['update_source:publisher']!;
    expect(ids.single, task.requestId);
    expect(result.body['tasks'], [
      {'source_id': 'publisher', 'task_id': task.requestId},
    ]);
    expect(task.arguments['force'], true);
    await task.done;
    expect(
      (await request('GET', '/api/tasks/${ids.single}')).body['running'],
      false,
    );
    final replacement = await request('POST', '/api/sources/publisher/updates');
    expect(replacement.status, 200);
    expect((await request('GET', '/api/tasks/${ids.single}')).status, 404);
    await model.tasks.sources['update_source:publisher']!.done;
    expect((await request('GET', '/api/tasks/not-a-remote-task')).status, 404);
    expect(
      (await request('POST', '/api/sources/fallback/updates', body: {})).status,
      422,
    );
  });

  test(
    'update-all sends active source IDs to Core and respects empty selection',
    () async {
      await remote.stop();
      remote.dispose();
      model.dispose();
      client = RemoteClient('cancel_wait');
      model = AppModel(client);
      remote = RemoteServer(model);
      await remote.start('127.0.0.1', port: 0);
      final started = await request('POST', '/api/sources/publisher/updates');
      expect(started.status, 200);
      client.updateTargets = [];
      final result = await request(
        'POST',
        '/api/updates',
        body: {'force': true},
      );
      expect(result.status, 200);
      expect(result.body, {'task_ids': [], 'tasks': []});
      expect(client.updateTargetRequests, [
        ['publisher'],
      ]);
      final task = model.tasks.sources['update_source:publisher']!;
      expect(task.requestId, started.body['task_id']);
      await task.cancel();
      await task.done;
    },
  );

  test('cancellation uses actual task handle and task receipt', () async {
    await remote.stop();
    remote.dispose();
    model.dispose();
    client = RemoteClient('cancel_wait');
    model = AppModel(client);
    remote = RemoteServer(model);
    await remote.start('127.0.0.1', port: 0);
    final result = await request(
      'POST',
      '/api/sources/publisher/updates',
      body: {},
    );
    final id = result.body['task_id'];
    expect((await request('GET', '/api/tasks/$id')).body['running'], true);
    expect(
      (await request('POST', '/api/tasks/$id/cancel')).body['cancel_requested'],
      true,
    );
    await model.tasks.sources['update_source:publisher']!.done;
    final receipt = await request('GET', '/api/tasks/$id');
    expect(receipt.body['running'], false);
    expect(receipt.body['error']['code'], 'task_cancelled');
  });

  test(
    'artwork accepts authenticated AppIDs from the active game list',
    () async {
      const path = '/api/games/artwork?appids=';
      expect((await request('GET', '${path}42')).status, 404);
      expect((await request('GET', '/api/games')).status, 200);
      expect(
        (await request('GET', '${path}42', authenticated: false)).status,
        401,
      );
      expect((await request('GET', '${path}42,no')).status, 400);
      expect((await request('GET', '${path}42,99')).status, 404);
      final valid = await request('GET', '${path}42,42');
      expect(valid.status, 200);
      expect(valid.body['posters']['42']['mime'], 'image/png');
      expect(client.artworkRequests, [
        [42],
      ]);
    },
  );

  test(
    'stopping Remote forgets handles and leaves the host task running',
    () async {
      await remote.stop();
      remote.dispose();
      model.dispose();
      client = RemoteClient('cancel_wait');
      model = AppModel(client);
      remote = RemoteServer(model);
      await remote.start('127.0.0.1', port: 0);
      final result = await request('POST', '/api/sources/publisher/updates');
      final task = model.tasks.sources['update_source:publisher']!;
      expect((await request('DELETE', '/api/sources/publisher')).status, 409);
      await remote.stop();
      expect(task.running, true);
      expect(task.cancelRequested, false);
      await remote.start('127.0.0.1', port: 0);
      expect(
        (await request('GET', '/api/tasks/${result.body['task_id']}')).status,
        404,
      );
      await task.cancel();
      await task.done;
    },
  );

  test(
    'stopping closes the socket and re-enabling invalidates the previous key',
    () async {
      final previousUrl = remote.url!;
      final previousKey = remote.accessKey!;
      expect(previousKey, matches(RegExp(r'^[0-9]{6}$')));
      await remote.stop();
      expect(remote.enabled, false);
      expect(remote.url, isNull);
      expect(remote.accessKey, isNull);
      await expectLater(
        http.getUrl(Uri.parse(previousUrl)),
        throwsA(isA<SocketException>()),
      );
      await remote.start('127.0.0.1', port: 0);
      expect(remote.accessKey, isNot(previousKey));
      expect(
        (await request('GET', '/api/sources', key: previousKey)).status,
        401,
      );
    },
  );

  test('default port stays fixed and falls back only while occupied', () async {
    const address = '127.0.0.2';
    await remote.stop();
    await remote.start(address);
    expect(Uri.parse(remote.url!).port, RemoteServer.preferredPort);
    await remote.stop();
    final occupied = await ServerSocket.bind(
      InternetAddress.anyIPv4,
      RemoteServer.preferredPort,
    );
    try {
      await remote.start(address);
      expect(Uri.parse(remote.url!).port, isNot(RemoteServer.preferredPort));
      await remote.stop();
    } finally {
      await occupied.close();
    }
    await remote.start(address);
    expect(Uri.parse(remote.url!).port, RemoteServer.preferredPort);
  });

  test('bind failure never reports a running URL or key', () async {
    await remote.stop();
    final occupied = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    try {
      await expectLater(
        remote.start('127.0.0.1', port: occupied.port),
        throwsA(isA<SocketException>()),
      );
      expect(remote.enabled, false);
      expect(remote.error, isA<SocketException>());
      expect(remote.url, isNull);
      expect(remote.accessKey, isNull);
    } finally {
      await occupied.close(force: true);
    }
  });
}
