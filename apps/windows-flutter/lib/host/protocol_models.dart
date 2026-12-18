import 'dart:convert';

class CoreError implements Exception {
  const CoreError(this.code, [this.detail]);
  final String code;
  final String? detail;
  @override
  String toString() => detail == null ? code : '$code: $detail';
}

const coreMethods = [
  'get_capabilities', 'scan', 'steam_library_artwork', 'project_instances',
  'preview', 'install_patch', 'list_transactions', 'recover', 'discard_plan',
  'cleanup_cache', 'cache_status', 'game_cache_status', 'cleanup_game_cache',
  'backup_status', 'cleanup_backups', 'list_sources', 'source_update_targets',
  'list_game_sources', 'set_source_enabled', 'set_source_name', 'set_game_source',
  'import_script_source', 'get_script_source', 'get_script_source_prompt',
  'set_source_update_interval', 'update_source', 'match_games', 'rematch_game',
  'remove_source',
];

const _contractVersions = {
  'projection_version': 5,
  'actions_version': 2,
  'outcome_version': 1,
  'request_validation_version': 3,
};
const _installerVersions = [
  'schema_version', 'selection_version', 'content_version',
  'adapter_version', 'policy_schema_version', 'report_schema_version',
];
const _sourceVersions = {
  'index_schema_version': 1, 'detail_schema_version': 1, 'match_schema_version': 1,
  'schedule_schema_version': 1, 'adapter_version': 1, 'encoding_version': 1,
  'script_api_version': 1, 'parser_version': 2,
};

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
  bool eq(Object? a, Object? b) => jsonEncode(a) == jsonEncode(b);
  final sources = value['sources'] as Map<String, dynamic>;
  final installer = value['installer'] as Map<String, dynamic>;
  final contracts = value['contracts'] as Map<String, dynamic>;
  if (!eq(value['methods'], coreMethods) ||
      !eq(sources['methods'], coreMethods.sublist(coreMethods.indexOf('list_sources'))) ||
      !sources.containsKey('script_api_version') ||
      _contractVersions.entries.any((e) => contracts[e.key] is! int || contracts[e.key] != e.value)) {
    throw const CoreError('capability_mismatch');
  }
  if (_installerVersions.any((k) => installer[k] is! int || installer[k] != 1) ||
      _sourceVersions.entries.any((e) => sources[e.key] is! int || sources[e.key] != e.value)) {
    throw const CoreError('installer_schema_unsupported');
  }
  if (installer['formats']['zip'] != 'supported' ||
      installer['formats']['7z'] != 'supported' ||
      installer['formats']['exe'] != 'supported' ||
      !eq(installer['strategies'], ['publisher_zip', 'publisher_7z', 'publisher_exe'])) {
    throw const CoreError('capability_mismatch');
  }
  for (final format in ['zip', '7z', 'exe']) {
    final link = installer['links'][format];
    if (link['available'] != (link['blockers'] as List).isEmpty) {
      throw const CoreError('capability_mismatch');
    }
  }
}

class WireProtocol {
  const WireProtocol();
  static final _codePattern = RegExp(r'^[a-z0-9_]+$');
  static const _events = {
    'install_progress', 'source_progress', 'source_update', 'match_progress', 'match_update',
  };
  static const _stages = {
    'connecting', 'downloading', 'validating', 'reading_archive',
    'extracting', 'planning', 'applying', 'rolling_back', 'cleanup',
  };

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
    final err = value['error'] as Map<String, dynamic>;
    final code = err['code'];
    return err.keys.every((k) => k == 'code' || k == 'detail') &&
        code is String &&
        _codePattern.hasMatch(code) &&
        !code.endsWith('\n') &&
        (err['detail'] == null || err['detail'] is String);
  }

  dynamic response(dynamic value, String id, String method) {
    if (value is! Map<String, dynamic>) throw const CoreError('invalid_core_response');
    if (value['protocol_version'] is! int || value['protocol_version'] != 5) {
      throw const CoreError('unsupported_protocol');
    }
    if (value['request_id'] != id || value.length != 4) {
      throw const CoreError('invalid_core_response');
    }
    if (value['ok'] == false) {
      if (!isErrorResponse(value, id)) throw const CoreError('invalid_core_response');
      throw CoreError(value['error']['code'] as String, value['error']['detail'] as String?);
    }
    if (value['ok'] != true || !value.containsKey('result')) {
      throw const CoreError('invalid_core_response');
    }
    final result = value['result'];
    if (method == 'get_capabilities') {
      if (result is! Map<String, dynamic>) throw const CoreError('capability_mismatch');
      validateCapabilities(result);
    }
    return result;
  }

  void event(Map<String, dynamic> value, String id) {
    if (value['protocol_version'] is! int || value['protocol_version'] != 5) {
      throw const CoreError('unsupported_protocol');
    }
    final seq = value['sequence'];
    if (value['request_id'] != id ||
        seq is! int ||
        seq < 0 ||
        seq > 9007199254740991 ||
        !_events.contains(value['event'])) {
      throw const CoreError('invalid_core_response');
    }
    if (value['event'] == 'install_progress' &&
        (!_stages.contains(value['stage']) ||
            (value['substage'] != null && value['stage'] != 'applying'))) {
      throw const CoreError('invalid_core_response');
    }
  }
}
