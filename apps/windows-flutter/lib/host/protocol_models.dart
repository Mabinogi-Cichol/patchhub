import 'dart:convert';

class CoreError implements Exception {
  const CoreError(this.code, [this.detail]);
  final String code;
  final String? detail;
  @override
  String toString() => detail == null ? code : '$code: $detail';
}

const coreMethods = [
  'get_capabilities',
  'scan',
  'steam_library_artwork',
  'project_instances',
  'preview',
  'install_patch',
  'list_transactions',
  'recover',
  'discard_plan',
  'cleanup_cache',
  'cache_status',
  'game_cache_status',
  'cleanup_game_cache',
  'backup_status',
  'cleanup_backups',
  'list_sources',
  'source_update_targets',
  'list_game_sources',
  'set_source_enabled',
  'set_source_name',
  'set_game_source',
  'import_script_source',
  'get_script_source',
  'get_script_source_prompt',
  'set_source_update_interval',
  'update_source',
  'match_games',
  'rematch_game',
  'remove_source',
];

void validateCapabilities(Map<String, dynamic> value) {
  try {
    _validateCapabilities(value);
  } on CoreError {
    rethrow;
  } on TypeError {
    throw const CoreError('capability_mismatch');
  } on NoSuchMethodError {
    throw const CoreError('capability_mismatch');
  }
}

void _validateCapabilities(Map<String, dynamic> value) {
  if (value['protocol_version'] is! int || value['protocol_version'] != 5) {
    throw const CoreError('unsupported_protocol');
  }
  bool equal(Object? left, Object? right) =>
      jsonEncode(left) == jsonEncode(right);
  if (!equal(value['methods'], coreMethods) ||
      !equal(
        value['sources']['methods'],
        coreMethods.sublist(coreMethods.indexOf('list_sources')),
      )) {
    throw const CoreError('capability_mismatch');
  }
  final contracts = value['contracts'] as Map<String, dynamic>;
  for (final key in [
    'projection_version',
    'actions_version',
    'outcome_version',
    'request_validation_version',
  ]) {
    if (contracts[key] is! int ||
        contracts[key] !=
            (key == 'projection_version'
                ? 5
                : key == 'request_validation_version'
                ? 3
                : key == 'actions_version'
                ? 2
                : 1)) {
      throw const CoreError('capability_mismatch');
    }
  }
  final installer = value['installer'] as Map<String, dynamic>;
  final sources = value['sources'] as Map<String, dynamic>;
  if (!sources.containsKey('script_api_version')) {
    throw const CoreError('capability_mismatch');
  }
  for (final key in [
    'schema_version',
    'selection_version',
    'content_version',
    'adapter_version',
    'policy_schema_version',
    'report_schema_version',
  ]) {
    if (installer[key] is! int || installer[key] != 1) {
      throw const CoreError('installer_schema_unsupported');
    }
  }
  for (final key in [
    'index_schema_version',
    'detail_schema_version',
    'match_schema_version',
    'schedule_schema_version',
    'adapter_version',
    'encoding_version',
    'script_api_version',
  ]) {
    if (sources[key] is! int || sources[key] != 1) {
      throw const CoreError('installer_schema_unsupported');
    }
  }
  if (sources['parser_version'] is! int || sources['parser_version'] != 2) {
    throw const CoreError('installer_schema_unsupported');
  }
  if (installer['formats']['zip'] != 'supported' ||
      installer['formats']['exe'] != 'supported' ||
      !equal(installer['strategies'], ['publisher_zip', 'publisher_exe'])) {
    throw const CoreError('capability_mismatch');
  }
  for (final format in ['zip', 'exe']) {
    final link = installer['links'][format];
    if (link['available'] != (link['blockers'] as List).isEmpty) {
      throw const CoreError('capability_mismatch');
    }
  }
}

class WireProtocol {
  const WireProtocol();

  static bool isErrorResponse(dynamic value, String id) {
    if (value is! Map<String, dynamic> ||
        value['protocol_version'] is! int ||
        value['protocol_version'] != 5 ||
        value['request_id'] != id ||
        value.length != 4 ||
        value['ok'] != false ||
        value['error'] is! Map<String, dynamic>) {
      return false;
    }
    final error = value['error'] as Map<String, dynamic>;
    final code = error['code'];
    return error.keys.every((key) => key == 'code' || key == 'detail') &&
        code is String &&
        RegExp(r'^[a-z0-9_]+$').hasMatch(code) &&
        !code.endsWith('\n') &&
        (error['detail'] == null || error['detail'] is String);
  }

  dynamic response(dynamic value, String id, String method) {
    if (value is! Map<String, dynamic>) {
      throw const CoreError('invalid_core_response');
    }
    if (value['protocol_version'] is! int || value['protocol_version'] != 5) {
      throw const CoreError('unsupported_protocol');
    }
    if (value['request_id'] != id || value.length != 4) {
      throw const CoreError('invalid_core_response');
    }
    if (value['ok'] == false) {
      if (!isErrorResponse(value, id)) {
        throw const CoreError('invalid_core_response');
      }
      throw CoreError(
        value['error']['code'] as String,
        value['error']['detail'] as String?,
      );
    }
    if (value['ok'] != true || !value.containsKey('result')) {
      throw const CoreError('invalid_core_response');
    }
    final result = value['result'];
    if (method == 'get_capabilities') {
      if (result is! Map<String, dynamic>) {
        throw const CoreError('capability_mismatch');
      }
      validateCapabilities(result);
    }
    return result;
  }

  void event(Map<String, dynamic> value, String id) {
    if (value['protocol_version'] is! int || value['protocol_version'] != 5) {
      throw const CoreError('unsupported_protocol');
    }
    final sequence = value['sequence'];
    if (value['request_id'] != id ||
        sequence is! int ||
        sequence < 0 ||
        sequence > 9007199254740991 ||
        !const [
          'install_progress',
          'source_progress',
          'source_update',
          'match_progress',
          'match_update',
        ].contains(value['event'])) {
      throw const CoreError('invalid_core_response');
    }
    if (value['event'] == 'install_progress' &&
        (!const [
              'connecting',
              'downloading',
              'validating',
              'reading_archive',
              'extracting',
              'planning',
              'applying',
              'rolling_back',
              'cleanup',
            ].contains(value['stage']) ||
            value['substage'] != null && value['stage'] != 'applying')) {
      throw const CoreError('invalid_core_response');
    }
  }
}
