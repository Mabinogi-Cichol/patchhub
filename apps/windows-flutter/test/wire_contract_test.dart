import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';

import 'support/wire_schema.dart';

void main() {
  final source = File('../../packages/contracts/generated/v5.schema.json')
      .readAsStringSync();
  final protocol = SchemaContract(jsonDecode(source) as Map<String, dynamic>);
  final cases = jsonDecode(
    File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync(),
  );
  const runtime = WireProtocol();
  test('production accepts payloads without recursive schema validation', () {
    final payload = {
      'future': {'value': 1.5},
    };
    expect(
      runtime.response(
        {
          'protocol_version': 5,
          'request_id': 'fixture',
          'ok': true,
          'result': payload,
        },
        'fixture',
        'scan',
      ),
      same(payload),
    );
  });
  test(
    'production error envelopes preserve absent, null and complete detail',
    () {
      for (final error in [
        {'code': 'invalid_core_response'},
        {'code': 'invalid_core_response', 'detail': null},
        {
          'code': 'new_domain_error',
          'detail': List.filled(1000, '完整错误\n').join(),
        },
      ]) {
        final row = {
          'protocol_version': 5,
          'request_id': 'fixture',
          'ok': false,
          'error': error,
        };
        expect(WireProtocol.isErrorResponse(row, 'fixture'), isTrue);
        expect(
          () => runtime.response(row, 'fixture', 'scan'),
          throwsA(
            isA<CoreError>()
                .having((error) => error.code, 'code', error['code'])
                .having((error) => error.detail, 'detail', error['detail']),
          ),
        );
      }
    },
  );
  test('production rejects malformed envelopes', () {
    for (final row in [
      {
        'protocol_version': 5.0,
        'request_id': 'fixture',
        'ok': true,
        'result': {},
      },
      {'protocol_version': 5, 'request_id': 'wrong', 'ok': true, 'result': {}},
      {
        'protocol_version': 5,
        'request_id': 'fixture',
        'ok': 'true',
        'result': {},
      },
      {'protocol_version': 5, 'request_id': 'fixture', 'ok': true},
      {
        'protocol_version': 5,
        'request_id': 'fixture',
        'ok': true,
        'result': {},
        'extra': 1,
      },
      for (final error in [
        {},
        {'code': ''},
        {'code': 'bad; text'},
        {'code': 'bad\n'},
        {'code': 'valid', 'detail': 1},
        {'code': 'valid', 'extra': 1},
      ])
        {
          'protocol_version': 5,
          'request_id': 'fixture',
          'ok': false,
          'error': error,
        },
    ]) {
      expect(WireProtocol.isErrorResponse(row, 'fixture'), isFalse);
      expect(
        () => runtime.response(row, 'fixture', 'scan'),
        throwsA(isA<CoreError>()),
      );
    }
  });
  test('production accepts every generated install stage', () {
    final event =
        (cases['events'] as List).firstWhere(
              (item) => item['name'] == 'install_progress',
            )['event']
            as Map<String, dynamic>;
    for (final stage
        in (jsonDecode(source)[r'$defs']['InstallStage']['enum'] as List)) {
      runtime.event({...event, 'stage': stage, 'substage': null}, 'fixture');
    }
  });
  test('startup versions require JSON integers', () {
    for (final mutation in [
      ['protocol_version', null, 5.0, 'unsupported_protocol'],
      ['contracts', 'outcome_version', 1.0, 'capability_mismatch'],
      ['installer', 'schema_version', 1.0, 'installer_schema_unsupported'],
      ['sources', 'script_api_version', 1.0, 'installer_schema_unsupported'],
    ]) {
      final caps = jsonDecode(
        jsonEncode(
          (cases['responses'] as List).firstWhere(
            (item) => item['name'] == 'get_capabilities-success',
          )['response']['result'],
        ),
      ) as Map<String, dynamic>;
      if (mutation[1] == null) {
        caps[mutation[0] as String] = mutation[2];
      } else {
        caps[mutation[0]][mutation[1]] = mutation[2];
      }
      expect(
        () => validateCapabilities(caps),
        throwsA(
          isA<CoreError>().having((error) => error.code, 'code', mutation[3]),
        ),
      );
    }
  });
  for (final item in cases['responses'] as List) {
    test('response ${item['name']}', () {
      final response = item['response'];
      final expected =
          item['error'] ??
          (response['ok'] == false ? response['error']['code'] : null);
      if (expected == null) {
        protocol.response(response, 'fixture', item['method'] as String);
      } else {
        expect(
          () =>
              protocol.response(response, 'fixture', item['method'] as String),
          throwsA(
            isA<CoreError>().having((error) => error.code, 'code', expected),
          ),
        );
      }
    });
  }
  for (final item in cases['events'] as List) {
    test('event ${item['name']}', () {
      if (item['error'] == null) {
        protocol.event(item['event'] as Map<String, dynamic>, 'fixture');
      } else {
        expect(
          () =>
              protocol.event(item['event'] as Map<String, dynamic>, 'fixture'),
          throwsA(
            isA<CoreError>().having(
              (error) => error.code,
              'code',
              item['error'],
            ),
          ),
        );
      }
    });
  }
}
