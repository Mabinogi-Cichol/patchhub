import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';

import 'support/test_harness.dart';

void main() {
  final binary = File('../../target/debug/patchhub-core${Platform.isWindows ? '.exe' : ''}').absolute;

  test('actual CoreClient roundtrips prompt, auto-id scripts and rejected edits across processes', () async {
    final temp = tempTestDir('patchhub-script-client-');
    final paths = CorePaths(binary: binary.path, stateDirectory: '${temp.path}/state');
    final client = CoreClient(paths, const WireProtocol());

    final prompt = await client.call('get_script_source_prompt') as Map<String, dynamic>;
    expect(prompt['prompt'], contains('docs/custom-subscription-sources.md'));
    expect(Directory(paths.stateDirectory).existsSync(), false);

    final bundled = await client.call('get_script_source', {'source_id': 'patchmoe'}) as Map;
    expect(bundled['rule']['adapter'], 'lua');
    expect(bundled['code'], contains('form_zh_cn'));

    final validScript = '-- ${'脚本源码' * 15000}\nreturn { meta = { name = "原生客户端测试", pages = {"https://example.com/patches/"}, page_hosts = {"example.com"}, download_hosts = {"dl.example.com"} }, collect_index = function() while true do end end }';
    await expectLater(
      client.call('import_script_source', {'source_id': 'patchmoe', 'api_version': 1, 'code': validScript}),
      throwsA(isA<CoreError>().having((e) => e.code, 'code', 'source_builtin_readonly')),
    );

    final imported = await client.call('import_script_source', {'api_version': 1, 'code': validScript}) as Map;
    final id = imported['rule']['id'] as String;
    expect(id, 'example-com');
    expect((await client.call('get_script_source', {'source_id': id}) as Map)['code'], validScript);

    for (final (bad, code) in const [
      ('return {', 'script_source_syntax_error'),
      ('return {}', 'invalid_source_meta'),
      ('while true do end\nreturn { meta = { pages = {"https://example.com/"} } }', 'script_source_init_limit_exceeded'),
    ]) {
      await expectLater(
        client.call('import_script_source', {'source_id': id, 'api_version': 1, 'code': bad}),
        throwsA(isA<CoreError>().having((e) => e.code, 'code', code)),
      );
    }

    const replacement = 'return { meta = { pages = {"https://example.com/"} }, collect_index = function() error("no") end }';
    await client.call('import_script_source', {'source_id': id, 'api_version': 1, 'code': replacement});
    expect((await CoreClient(paths, const WireProtocol()).call('get_script_source', {'source_id': id}) as Map)['code'], replacement);

    await client.call('remove_source', {'source_id': id});
    await expectLater(
      client.call('get_script_source', {'source_id': id}),
      throwsA(isA<CoreError>().having((e) => e.code, 'code', 'unknown_source')),
    );
  }, skip: binary.existsSync() ? false : 'Build Rust CLI first');
}
