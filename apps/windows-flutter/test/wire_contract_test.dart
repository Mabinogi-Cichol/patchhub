import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/library.dart';

import 'support/wire_schema.dart';

void main() {
  final source = File('../../packages/contracts/generated/v5.schema.json').readAsStringSync();
  final protocol = SchemaContract(jsonDecode(source) as Map<String, dynamic>);
  final cases = jsonDecode(File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync());
  const runtime = WireProtocol();
  final responses = (cases['responses'] as List).cast<Map<String, dynamic>>();

  test('runtime accepts payloads, preserves error details, rejects malformed envelopes, and parses scan snapshot', () {
    final payload = {'future': {'value': 1.5}};
    expect(runtime.response({'protocol_version': 5, 'request_id': 'f', 'ok': true, 'result': payload}, 'f', 'scan'), same(payload));

    for (final err in [
      {'code': 'invalid_core_response'},
      {'code': 'invalid_core_response', 'detail': null},
      {'code': 'new_domain_error', 'detail': List.filled(1000, '完整错误\n').join()},
    ]) {
      final row = {'protocol_version': 5, 'request_id': 'f', 'ok': false, 'error': err};
      expect(WireProtocol.isErrorResponse(row, 'f'), isTrue);
      expect(
        () => runtime.response(row, 'f', 'scan'),
        throwsA(isA<CoreError>().having((e) => e.code, 'code', err['code']).having((e) => e.detail, 'detail', err['detail'])),
      );
    }

    for (final row in [
      {'protocol_version': 5.0, 'request_id': 'f', 'ok': true, 'result': {}},
      {'protocol_version': 4, 'request_id': 'f', 'ok': true, 'result': {}},
      {'protocol_version': 5, 'request_id': 'wrong', 'ok': true, 'result': {}},
      {'protocol_version': 5, 'request_id': 'f', 'ok': 'true', 'result': {}},
      {'protocol_version': 5, 'request_id': 'f', 'ok': true},
      {'protocol_version': 5, 'request_id': 'f', 'ok': true, 'result': {}, 'extra': 1},
      for (final err in [{}, {'code': ''}, {'code': 'bad; text'}, {'code': 'bad\n'}, {'code': 'valid', 'detail': 1}, {'code': 'valid', 'extra': 1}])
        {'protocol_version': 5, 'request_id': 'f', 'ok': false, 'error': err},
    ]) {
      expect(WireProtocol.isErrorResponse(row, 'f'), isFalse);
      expect(() => runtime.response(row, 'f', 'scan'), throwsA(isA<CoreError>()));
    }

    final scanRes = responses.firstWhere((i) => i['name'] == 'scan-success');
    final snap = ScanSnapshot(runtime.response(scanRes['response'], 'fixture', 'scan') as Map<String, dynamic>);
    expect(snap.rows.single.id, 'instance');
    expect(snap.rows.single.matched, isTrue);
    expect(snap.rows.single.name, 'Fixture');
  });

  test('runtime accepts all generated install stages and requires integer capability versions', () {
    final ev = (cases['events'] as List).firstWhere((i) => i['name'] == 'install_progress')['event'] as Map<String, dynamic>;
    for (final stage in (jsonDecode(source)[r'$defs']['InstallStage']['enum'] as List)) {
      runtime.event({...ev, 'stage': stage, 'substage': null}, 'fixture');
    }
    for (final m in [
      ('protocol_version', null, 5.0, 'unsupported_protocol'),
      ('contracts', 'outcome_version', 1.0, 'capability_mismatch'),
      ('installer', 'schema_version', 1.0, 'installer_schema_unsupported'),
      ('sources', 'script_api_version', 1.0, 'installer_schema_unsupported'),
    ]) {
      final caps = jsonDecode(jsonEncode(responses.firstWhere((i) => i['name'] == 'get_capabilities-success')['response']['result'])) as Map<String, dynamic>;
      m.$2 == null ? caps[m.$1] = m.$3 : caps[m.$1][m.$2] = m.$3;
      expect(() => validateCapabilities(caps), throwsA(isA<CoreError>().having((e) => e.code, 'code', m.$4)));
    }
  });

  test('7z capabilities are required', () {
    for (final field in ['formats', 'links', 'strategies']) {
      final caps = jsonDecode(jsonEncode(responses.firstWhere((i) => i['name'] == 'get_capabilities-success')['response']['result'])) as Map<String, dynamic>;
      if (field == 'strategies') {
        caps['installer'][field].remove('publisher_7z');
      } else {
        caps['installer'][field].remove('7z');
      }
      expect(() => validateCapabilities(caps), throwsA(isA<CoreError>().having((e) => e.code, 'code', 'capability_mismatch')));
    }
  });

  for (final item in responses) {
    test('response ${item['name']}', () {
      final res = item['response'];
      final expected = item['error'] ?? (res['ok'] == false ? res['error']['code'] : null);
      expected == null
          ? protocol.response(res, 'fixture', item['method'] as String)
          : expect(() => protocol.response(res, 'fixture', item['method'] as String), throwsA(isA<CoreError>().having((e) => e.code, 'code', expected)));
    });
  }

  for (final item in cases['events'] as List) {
    test('event ${item['name']}', () {
      final ev = item['event'] as Map<String, dynamic>;
      item['error'] == null
          ? protocol.event(ev, 'fixture')
          : expect(() => protocol.event(ev, 'fixture'), throwsA(isA<CoreError>().having((e) => e.code, 'code', item['error'])));
    });
  }
}
