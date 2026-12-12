import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/test_harness.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  HttpOverrides.global = null;
  final binary = File('../../target/debug/patchhub-core${Platform.isWindows ? '.exe' : ''}').absolute;

  test('HTTP serves packaged assets and persists Lua management through the real core', () async {
    final temp = tempTestDir('patchhub-remote-native-');
    final paths = CorePaths(binary: binary.path, stateDirectory: '${temp.path}/state');
    final model = AppModel(CoreClient(paths, const WireProtocol()));
    final server = model.remote;
    final http = HttpClient();
    addTearDown(() async {
      http.close(force: true);
      await server.stop();
      await model.tasks.shutdown();
      model.dispose();
    });
    await server.start('127.0.0.1', port: 0);

    Future<({int status, dynamic body, String? csp})> req(String method, String path, [Object? body]) async {
      final r = await http.openUrl(method, Uri.parse('${server.url}$path'));
      r.headers.set(HttpHeaders.authorizationHeader, 'Bearer ${server.accessKey}');
      if (method != 'GET') r.headers.set('Origin', server.url!);
      if (body != null) {
        r.headers.contentType = ContentType.json;
        r.write(jsonEncode(body));
      }
      final res = await r.close();
      final text = await utf8.decoder.bind(res).join();
      return (
        status: res.statusCode,
        body: res.headers.contentType?.mimeType == 'application/json' ? jsonDecode(text) : text,
        csp: res.headers.value('Content-Security-Policy'),
      );
    }

    final nonces = <String>{};
    for (final p in const ['/', '/index.html', '/app.js', '/style.css']) {
      final asset = await req('GET', p);
      expect(asset.status, 200);
      final name = p == '/' ? 'index.html' : p.substring(1);
      final expected = File('../remote-web/dist/$name').readAsStringSync();
      expect(asset.csp, isNot(contains('unsafe-inline')));
      if (name == 'index.html') {
        final nonce = RegExp(r"'nonce-([^']+)'").firstMatch(asset.csp!)!.group(1)!;
        expect(asset.body, expected.replaceFirst('__PATCHHUB_STYLE_NONCE__', nonce));
        nonces.add(nonce);
      } else {
        expect(asset.body, expected);
      }
    }
    expect(nonces, hasLength(2));

    const code = 'return { meta = { name = "远程来源", role = "fallback_indexer", pages = {"https://example.com/"} }, discover = function() error("no") end }';
    final imported = await req('POST', '/api/sources', {'code': code});
    expect(imported.status, 200);
    final id = imported.body['rule']['id'] as String;
    expect((await req('GET', '/api/sources/$id/script')).body['code'], code);

    await Future.wait([
      model.mutate('set_source_enabled', {'source_id': id, 'enabled': false}),
      req('PUT', '/api/sources/$id/name', {'name': '远端改名'}),
    ]);
    final reopened = CoreClient(paths, const WireProtocol());
    final persisted = ((await reopened.call('list_sources') as Map)['sources'] as List).singleWhere((s) => s['id'] == id) as Map;
    expect(persisted['name'], '远端改名');
    expect(persisted['enabled'], false);

    const changed = '$code\n-- edited';
    expect((await req('PUT', '/api/sources/$id/script', {'code': changed})).status, 200);
    expect((await reopened.call('get_script_source', {'source_id': id}) as Map)['code'], changed);
    expect((await req('DELETE', '/api/sources/$id')).status, 200);
    expect(((await reopened.call('list_sources') as Map)['sources'] as List).any((s) => s['id'] == id), isFalse);
  }, skip: binary.existsSync() ? false : 'Build Rust CLI first');
}
