import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/remote_server.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/process_fixture_client.dart';
import 'support/test_harness.dart';

class _RemoteClient extends ProcessFixtureClient {
  _RemoteClient(super.scenario, [this.stateDir = '']);
  final String stateDir;
  @override
  CorePaths get paths => CorePaths(binary: '', stateDirectory: stateDir);

  int revision = 1, activeWrites = 0, maxWrites = 0, writeCount = 0;
  final artworkRequests = <Object?>[], updateTargetRequests = <Object?>[];
  List<String> updateTargets = ['publisher'];
  final sources = [
    {'id': 'publisher', 'role': 'publisher', 'enabled': true, 'name': '索引'},
    {'id': 'fallback', 'role': 'fallback_indexer', 'enabled': true, 'name': '补查'},
    {'id': 'disabled', 'role': 'publisher', 'enabled': false, 'name': '停用'},
  ];

  @override
  Future<Object?> call(String method, [Map<String, Object?> args = const {}]) async {
    switch (method) {
      case 'scan':
        return makeScan(rows: [
          for (final lib in ['library-a', 'library-b', 'missing'])
            makeRow(
              id: '42|$lib|$lib/common/example',
              appid: 42,
              name: 'Example',
              libraryPath: lib,
              availability: lib == 'missing' ? 'missing_directory' : 'installed',
            ),
        ]);
      case 'steam_library_artwork':
        artworkRequests.add(args['appids']);
        return {'posters': {'42': {'mime': 'image/png', 'base64': 'AA=='}}};
      case 'source_update_targets':
        updateTargetRequests.add(args['active_source_ids']);
        return {'source_ids': updateTargets};
      case 'list_transactions':
        return <Object>[];
      case 'list_sources':
        return makeSourcesResponse(sources: sources.map((s) => {...s}).toList(), revision: revision);
      case 'get_script_source':
        return {'source_id': args['source_id'], 'api_version': 1, 'code': 'return {}'};
      case 'get_script_source_prompt':
        return {'prompt': '提示词'};
    }
    writeCount++;
    activeWrites++;
    if (activeWrites > maxWrites) maxWrites = activeWrites;
    await Future<void>.delayed(const Duration(milliseconds: 5));
    try {
      if (args['code'] == 'bad') throw const CoreError('invalid_lua', 'Lua 错误');
      if (method == 'import_script_source') {
        return {
          'settings_revision': ++revision,
          'rule': {'id': args['source_id'] ?? 'imported', 'role': 'fallback_indexer', 'enabled': true},
        };
      }
      if (method == 'remove_source') {
        sources.removeWhere((s) => s['id'] == args['source_id']);
      } else {
        final s = sources.firstWhere((e) => e['id'] == args['source_id']);
        for (final k in ['enabled', 'name', 'interval_hours']) {
          if (args.containsKey(k)) s[k] = args[k] as Object;
        }
      }
      return {'settings_revision': ++revision};
    } finally {
      activeWrites--;
    }
  }
}

void main() {
  late _RemoteClient client;
  late AppModel model;
  late RemoteServer remote;
  late HttpClient http;

  Future<({int status, String body, HttpHeaders headers})> req(
    String method,
    String path, {
    bool auth = true,
    bool includeOrigin = true,
    String? origin,
    String? host,
    Object? jsonBody,
    List<int>? rawBody,
    Map<String, String> headers = const {},
  }) async {
    final uri = Uri.parse('${remote.url}$path');
    final r = await http.openUrl(method, uri);
    if (host != null) r.headers.set(HttpHeaders.hostHeader, host);
    if (auth) r.headers.set(HttpHeaders.authorizationHeader, 'Bearer ${remote.accessKey}');
    if (origin != null) {
      r.headers.set('Origin', origin);
    } else if (includeOrigin && method != 'GET') {
      r.headers.set('Origin', remote.url!);
    }
    headers.forEach(r.headers.set);
    if (jsonBody != null) {
      r.headers.contentType = ContentType.json;
      r.write(jsonEncode(jsonBody));
    } else if (rawBody != null) {
      r.add(rawBody);
    }
    final res = await r.close();
    return (status: res.statusCode, body: await utf8.decoder.bind(res).join(), headers: res.headers);
  }

  Future<void> startRemote([String scenario = 'ok', String stateDir = '']) async {
    client = _RemoteClient(scenario, stateDir);
    model = AppModel(client);
    remote = RemoteServer(
      model,
      loadAsset: (name) async => Uint8List.fromList(utf8.encode(name == 'index.html' ? '<style nonce="__PATCHHUB_STYLE_NONCE__"></style>' : name)),
    );
    await remote.start('127.0.0.1', port: 0);
  }

  setUp(() => http = HttpClient());
  tearDown(() async {
    http.close(force: true);
    await remote.stop();
    model.dispose();
  });

  test('auth, CSP, host, origin, and static assets are enforced', () async {
    await startRemote();
    final page = await req('GET', '/', auth: false);
    expect(page.status, 200);
    expect(page.body, isNot(contains(remote.accessKey!)));
    expect(page.headers.value('content-security-policy'), contains('nonce-'));

    expect((await req('GET', '/api/sources', auth: false)).status, 401);
    expect((await req('GET', '/api/sources', host: 'evil.local')).status, 403);
    expect((await req('POST', '/api/sources', origin: 'http://evil.local', jsonBody: {'code': 'return {}'})).status, 403);
    expect((await req('GET', '/api/sources')).status, 200);
    expect((await req('GET', '/api/arbitrary-rpc')).status, 404);
    expect((await req('GET', '/not-a-bundled-file')).status, 404);
    expect(jsonDecode((await req('GET', '/api/tasks/unknown/extra')).body)['code'], 'task_not_found');
    for (final origin in ['http://other.local', 'null']) {
      expect((await req('POST', '/api/sources', origin: origin, jsonBody: {'code': 'return {}'})).status, 403);
    }
    expect((await req('POST', '/api/sources', includeOrigin: false, jsonBody: {'code': 'return {}'})).status, 403);
    expect(client.writeCount, 0);
  });

  test('games, artwork, upload lifecycle, and cleanup', () async {
    final dir = tempTestDir('remote-upload-');
    await startRemote('ok', dir.path);
    final gamesRes = await req('GET', '/api/games');
    final games = (jsonDecode(gamesRes.body)['games'] as List).cast<Map<String, dynamic>>();
    expect(games.length, 2);
    expect(games.map((game) => game['game_id']).toSet(), hasLength(2));
    expect(games.map((game) => game['library']), ['library-a', 'library-b']);
    expect(games.every((game) => !game.containsKey('instance_id')), isTrue);

    // Refresh preserves game_id
    final games2 = (jsonDecode((await req('GET', '/api/games')).body)['games'] as List);
    expect(games2.first['game_id'], games.first['game_id']);

    // Artwork allows only active appids
    expect((await req('GET', '/api/games/artwork?appids=42')).status, 200);
    expect((await req('GET', '/api/games/artwork?appids=999')).status, 404);
    expect((await req('GET', '/api/games/artwork?appids=abc')).status, 400);

    Future<({int status, String body, HttpHeaders headers})> upload(String id, List<int> bytes) => req(
      'POST', '/api/games/$id/installations', rawBody: bytes,
      headers: {
        HttpHeaders.contentTypeHeader: 'application/octet-stream',
        'X-Patch-Format': 'zip',
        'X-Submission-Id': '11111111-1111-4111-8111-111111111111',
      },
    );
    final gameId = games.first['game_id'] as String;
    expect((await upload('unknown', [1])).status, 404);
    expect((await upload(gameId, [])).status, 400);
    expect(model.tasks.installation, isNull);
    final uploadRes = await upload(gameId, [1, 2, 3, 4]);
    expect(uploadRes.status, 202);
    final taskId = jsonDecode(uploadRes.body)['task_id'] as String;
    await model.tasks.installation!.done;
    await remote.waitForInstallCleanup();
    final uploadDir = Directory('${dir.path}/host-v3/remote-uploads');
    expect(uploadDir.listSync(), isEmpty);

    final cur = jsonDecode((await req('GET', '/api/games/installations/current')).body);
    expect(cur['installation']['task_id'], taskId);
  });

  test('source CRUD, serialized writes, update targets, and cancellation', () async {
    await startRemote('cancel_wait');
    expect((await req('GET', '/api/script-prompt')).status, 200);
    final invalid = await req('POST', '/api/sources', jsonBody: {'code': 'bad'});
    expect(invalid.status, 422);
    expect(jsonDecode(invalid.body), {'code': 'invalid_lua', 'detail': 'Lua 错误'});
    expect((await req('PUT', '/api/sources/fallback/enabled', jsonBody: {'enabled': 'yes'})).status, 400);

    // Concurrent local and remote writes serialize
    final results = await Future.wait([
      model.mutate('set_source_name', {'source_id': 'publisher', 'name': 'A'}),
      req('PUT', '/api/sources/publisher/name', jsonBody: {'name': 'B'}),
      req('PUT', '/api/sources/publisher/enabled', jsonBody: {'enabled': true}),
      req('PUT', '/api/sources/publisher/interval', jsonBody: {'interval_hours': 12}),
    ]);
    expect(client.maxWrites, 1);
    expect((results[1] as dynamic).status, 200);

    // Update-all & task cancel
    final upd = await req('POST', '/api/updates', jsonBody: {'force': false});
    expect(upd.status, 200);
    final taskId = (jsonDecode(upd.body)['task_ids'] as List).single as String;
    expect(client.updateTargetRequests.single, isEmpty);
    client.updateTargets.clear();
    final nextUpdate = jsonDecode((await req('POST', '/api/updates')).body);
    expect(nextUpdate['task_ids'], isEmpty);
    expect(client.updateTargetRequests.last, ['publisher']);
    expect(jsonDecode((await req('GET', '/api/tasks/$taskId')).body)['running'], isTrue);
    final cancelRes = await req('POST', '/api/tasks/$taskId/cancel');
    expect(cancelRes.status, 200);
    expect(jsonDecode(cancelRes.body)['cancel_requested'], isTrue);
    await model.tasks.sources.values.first.done;
    expect(jsonDecode((await req('GET', '/api/tasks/$taskId')).body)['error']['code'], 'task_cancelled');

    // Fallback role cannot update
    expect((await req('POST', '/api/sources/fallback/updates')).status, 422);
    expect((await req('DELETE', '/api/sources/disabled')).status, 200);
  });

  test('stalled upload occupies one slot and stop discards it', () async {
    final dir = tempTestDir('remote-stalled-');
    await startRemote('ok', dir.path);
    final games = jsonDecode((await req('GET', '/api/games')).body)['games'] as List;
    final path = '/api/games/${games.first['game_id']}/installations';
    final url = Uri.parse(remote.url!);
    final socket = await Socket.connect(url.host, url.port);
    socket.listen((_) {}, onError: (Object _) {});
    try {
      socket.write('POST $path HTTP/1.1\r\nHost: ${url.authority}\r\n'
          'Authorization: Bearer ${remote.accessKey}\r\nOrigin: $url\r\n'
          'Content-Type: application/octet-stream\r\nX-Patch-Format: exe\r\n'
          'X-Submission-Id: 11111111-1111-4111-8111-111111111111\r\nContent-Length: 10\r\n\r\nMZ');
      await socket.flush();
      while (jsonDecode((await req('GET', '/api/games/installations/current')).body)['installation'] == null) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
      expect((await req('POST', path, rawBody: [1], headers: {
        HttpHeaders.contentTypeHeader: 'application/octet-stream', 'X-Patch-Format': 'zip',
        'X-Submission-Id': '22222222-2222-4222-8222-222222222222',
      })).status, 409);
      await remote.stop().timeout(const Duration(seconds: 2));
      expect(model.tasks.installation, isNull);
      expect(Directory('${dir.path}/host-v3/remote-uploads').listSync(), isEmpty);
    } finally {
      socket.destroy();
    }
  });

  test('stop invalidates key and bind failures never report a running service', () async {
    await startRemote();
    final oldKey = remote.accessKey;
    final oldUrl = remote.url;
    await remote.stop();
    expect(remote.enabled, isFalse);
    await remote.start('127.0.0.1', port: 0);
    expect(remote.accessKey, isNot(oldKey));
    expect(oldUrl, isNotNull);

    await remote.stop();
    await expectLater(remote.start('0.0.0.0'), throwsA(isA<CoreError>()));
    expect(remote.enabled, isFalse);
    expect(remote.url, isNull);
    final occupied = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => occupied.close(force: true));
    await expectLater(remote.start('127.0.0.1', port: occupied.port), throwsA(isA<SocketException>()));
    expect(remote.enabled, isFalse);
    expect(remote.error, isA<SocketException>());
    expect(remote.url, isNull);
    expect(remote.accessKey, isNull);
  });

  test('default port stays fixed and falls back while occupied', () async {
    const address = '127.0.0.2';
    await startRemote();
    await remote.stop();
    await remote.start(address);
    expect(Uri.parse(remote.url!).port, RemoteServer.preferredPort);
    await remote.stop();
    final occupied = await ServerSocket.bind(InternetAddress.anyIPv4, RemoteServer.preferredPort);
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
}
