import 'dart:convert';

import 'package:patchhub_windows/host/core_client.dart';

class SchemaContract {
  SchemaContract(this.schema);
  final Map<String, dynamic> schema;
  static const results = {
    'get_capabilities': 'Capabilities', 'scan': 'ScanReport',
    'steam_library_artwork': 'SteamLibraryArtworkResult', 'project_instances': 'ProjectInstancesResult',
    'preview': 'PreviewReport', 'install_patch': 'InstallerOutcome',
    'list_transactions': 'TransactionRecords', 'recover': 'Transactions', 'discard_plan': 'Transaction',
    'cleanup_cache': 'CleanupResult', 'cache_status': 'CacheInventory',
    'game_cache_status': 'CacheInventory', 'cleanup_game_cache': 'CleanupResult',
    'backup_status': 'BackupInventory', 'cleanup_backups': 'BackupCleanupResult',
    'list_sources': 'SourceListSnapshot', 'source_update_targets': 'SourceUpdateTargetsResult',
    'list_game_sources': 'GameSources', 'set_source_enabled': 'SourceEnabledResult',
    'set_source_name': 'SourceNameResult', 'set_game_source': 'GameSourceResult',
    'import_script_source': 'AddSourceResult', 'get_script_source': 'ScriptSourceDocument',
    'get_script_source_prompt': 'ScriptSourcePromptResult',
    'set_source_update_interval': 'SetSourceIntervalResult', 'update_source': 'SourceUpdateResult',
    'match_games': 'MatchGamesResult', 'rematch_game': 'MatchGamesResult', 'remove_source': 'SourceRemovedResult',
  };

  static bool equal(dynamic a, dynamic b) {
    if (a is List && b is List) return a.length == b.length && Iterable.generate(a.length).every((i) => equal(a[i], b[i]));
    if (a is Map && b is Map) return a.length == b.length && a.keys.every((k) => b.containsKey(k) && equal(a[k], b[k]));
    return a == b;
  }

  bool matches(dynamic value, dynamic rule) {
    if (rule is bool) return rule;
    if (rule[r'$ref'] case final String ref) {
      dynamic target = schema;
      for (final t in ref.substring(2).split('/')) {
        target = target[t.replaceAll('~1', '/').replaceAll('~0', '~')];
      }
      return matches(value, target);
    }
    if (rule.containsKey('const') && !equal(value, rule['const'])) return false;
    if (rule['enum'] case final List vals when !vals.any((i) => equal(value, i))) return false;
    for (final name in ['anyOf', 'oneOf', 'allOf']) {
      if (rule[name] case final List vars) {
        final count = vars.where((v) => matches(value, v)).length;
        if ((name == 'anyOf' && count == 0) || (name == 'oneOf' && count != 1) || (name == 'allOf' && count != vars.length)) {
          return false;
        }
      }
    }
    final type = rule['type'];
    if (type != null) {
      bool valid(dynamic t) => switch (t) {
        'object' => value is Map, 'array' => value is List, 'string' => value is String,
        'boolean' => value is bool, 'null' => value == null, 'integer' => value is int,
        'number' => value is num, _ => false,
      };
      if (type is List ? !type.any(valid) : !valid(type)) return false;
    }
    if (value is num) {
      if ((rule['minimum'] is num && value < rule['minimum']) ||
          (rule['maximum'] is num && value > rule['maximum']) ||
          (rule['format'] == 'uint32' && (value < 0 || value > 4294967295))) {
        return false;
      }
    }
    if (value is String) {
      if ((rule['minLength'] is int && value.runes.length < rule['minLength']) ||
          (rule['maxLength'] is int && value.runes.length > rule['maxLength']) ||
          (rule['pattern'] is String && !RegExp(rule['pattern'] as String).hasMatch(value)) ||
          (rule['x-max-utf8-bytes'] is int && utf8.encode(value).length > rule['x-max-utf8-bytes'])) {
        return false;
      }
    }
    if (value is Map) {
      if ((rule['required'] as List? ?? []).any((k) => !value.containsKey(k))) return false;
      final props = rule['properties'] as Map? ?? {};
      for (final k in value.keys) {
        if (props.containsKey(k) ? !matches(value[k], props[k]) : rule['additionalProperties'] == false) return false;
      }
    }
    if (value is List) {
      if ((rule['minItems'] is int && value.length < rule['minItems']) ||
          (rule['maxItems'] is int && value.length > rule['maxItems']) ||
          (rule.containsKey('items') && !value.every((i) => matches(i, rule['items'])))) {
        return false;
      }
    }
    return true;
  }

  static const _idKeys = {
    'id', 'request_id', 'instance_id', 'release_id', 'selection_id',
    'plan_id', 'source_id', 'transaction_id', 'content_id', 'candidate_id',
  };

  void bounds(dynamic value) {
    if (value is num && (value is! int || value.abs() > 9007199254740991)) {
      throw const CoreError('invalid_core_response');
    }
    if (value is List) {
      for (final item in value) {
        bounds(item);
      }
    } else if (value is Map) {
      for (final e in value.entries) {
        if (_idKeys.contains(e.key) && e.value is String) {
          final s = e.value as String;
          final limit = e.key == 'request_id' ? 128 : e.key == 'instance_id' ? 16384 : 256;
          if (s.isEmpty || utf8.encode(s).length > limit || s.runes.any((c) => c < 32 || (c >= 127 && c <= 159))) {
            throw const CoreError('invalid_core_response');
          }
        }
        bounds(e.value);
      }
    }
  }

  dynamic response(dynamic value, String id, String method) {
    if (value is! Map<String, dynamic>) throw const CoreError('invalid_core_response');
    if (value['protocol_version'] != 5) throw const CoreError('unsupported_protocol');
    if (value['request_id'] != id || value.length != 4) throw const CoreError('invalid_core_response');
    bounds(value);
    if (value['ok'] == false) {
      if (!matches(value, schema[r'$defs']['ErrorResponse'])) throw const CoreError('invalid_core_response');
      throw CoreError(value['error']['code'] as String, value['error']['detail'] as String?);
    }
    if (value['ok'] != true || !value.containsKey('result')) throw const CoreError('invalid_core_response');
    final result = value['result'];
    if (method == 'get_capabilities') validateCapabilities(result as Map<String, dynamic>);
    if (!matches(result, schema[r'$defs'][results[method]])) throw const CoreError('invalid_core_response');
    return result;
  }

  void event(Map<String, dynamic> value, String id) {
    if (value['protocol_version'] != 5) throw const CoreError('unsupported_protocol');
    if (value['request_id'] != id) throw const CoreError('invalid_core_response');
    bounds(value);
    if (!matches(value, schema[r'$defs']['Event'])) throw const CoreError('invalid_core_response');
    final fields = switch (value['event']) {
      'install_progress' => const ['instance_id', 'selection_id', 'substage', 'total_bytes', 'total_files', 'current_file', 'archive_bytes'],
      'match_update' => const ['instance_id'],
      _ => const <String>[],
    };
    if (fields.any((k) => !value.containsKey(k))) throw const CoreError('invalid_core_response');
  }
}
