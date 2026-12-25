import 'package:flutter/material.dart';

import '../i18n/app_i18n.dart';
import '../models/library.dart';
import 'patch_status_tone.dart';

String displayGamePath(String path) => path.startsWith(r'\\?\UNC\')
    ? r'\\' + path.substring(8)
    : RegExp(r'^\\\\\?\\[A-Za-z]:\\').hasMatch(path)
    ? path.substring(4)
    : path;

enum GameFilter {
  matched('windows.library.filter_matched', Icons.science_outlined),
  installed('windows.library.filter_installed', Icons.task_alt),
  all('windows.library.filter_all', Icons.grid_view_rounded),
  attention('windows.library.filter_attention', Icons.error_outline);

  const GameFilter(this._labelKey, this.icon);
  final String _labelKey;
  String get label => tr(_labelKey);
  final IconData icon;

  bool includes(GameRow row) => switch (this) {
    GameFilter.matched => row.matched,
    GameFilter.installed => row.patchInstalled,
    GameFilter.all => true,
    GameFilter.attention => needsAttention(row),
  };
}

bool needsAttention(GameRow row) =>
    row.game['availability'] != 'installed' ||
    row.patches.any((p) => (p['blockers'] as List).isNotEmpty);

List<GameRow> filterGames(List<GameRow> rows, GameFilter filter, String query) {
  final search = query.trim().toLowerCase();
  return rows.where((row) {
    if (search.isNotEmpty &&
        !'${row.game['name']} ${row.game['localized_name'] ?? ''} ${row.game['appid']}'
            .toLowerCase()
            .contains(search)) {
      return false;
    }
    return filter.includes(row);
  }).toList();
}

({String label, PatchStatusTone tone}) rowStatus(GameRow row, {bool querying = false}) {
  if (row.patchInstalled) return (label: tr('windows.library.filter_installed'), tone: PatchStatusTone.success);
  if (querying) return (label: tr('windows.library.querying'), tone: PatchStatusTone.querying);
  if (row.patches.any((p) => p['actions']['automatic']['available'] == true)) {
    return (label: tr('windows.library.available'), tone: PatchStatusTone.accent);
  }
  if (row.patches.isNotEmpty || (row.discovery?['candidates'] as List? ?? []).isNotEmpty) {
    return (label: tr('windows.library.source_found'), tone: row.matched ? PatchStatusTone.accent : PatchStatusTone.neutral);
  }
  return (label: tr('windows.library.no_result'), tone: PatchStatusTone.neutral);
}

String? patchKey(Map<String, dynamic>? patch) =>
    (patch?['selection_id'] ?? patch?['release_id']) as String?;

class DisplayEntry {
  DisplayEntry.installable(this.key, this.patch, this.choices) : candidate = null;
  DisplayEntry.discovery(this.key, this.candidate) : patch = null, choices = const [];
  final String key;
  final Map<String, dynamic>? patch, candidate;
  final List<Map<String, dynamic>> choices;
  String get selectionKey => candidate != null
      ? 'candidate:${candidate!['source_id'] ?? ''}:${candidate!['candidate_id']}'
      : key;
  bool get installable => patch != null;
  String get title => (patch?['name'] ?? candidate!['patch_title']) as String;

  Map<String, dynamic>? candidateFor(GameRow row, Map<String, dynamic>? choice) =>
      candidate ?? (row.discovery?['candidates'] as List? ?? const [])
          .cast<Map<String, dynamic>>()
          .where((item) => item['candidate_id'] == choice?['candidate_id'])
          .firstOrNull;
}

List<DisplayEntry> displayEntries(GameRow row) {
  final candidates = ((row.discovery?['candidates'] as List?) ?? []).cast<Map<String, dynamic>>();
  final discovery = candidates
      .where((c) => !row.patches.any((p) => p['candidate_id'] == c['candidate_id']))
      .toList();
  final patches = row.patches.where((p) =>
      p['compatibility'] == 'manual_selection_required' ||
      p['actions']['overwrite']['available'] == true ||
      !row.patches.any((o) =>
          o['candidate_id'] == p['candidate_id'] &&
          o['compatibility'] == 'manual_selection_required' &&
          o['actions']['overwrite']['available'] == true)).toList();
  final order = {for (var i = 0; i < patches.length; i++) patches[i]: i};
  int rank(Map<String, dynamic> p) => switch (
      candidates.where((c) => c['candidate_id'] == p['candidate_id']).firstOrNull?['variant']) {
    'base' => 0,
    'unknown' => 1,
    _ => 2,
  };
  patches.sort((a, b) {
    final cmp = rank(a).compareTo(rank(b));
    return cmp != 0 ? cmp : order[a]!.compareTo(order[b]!);
  });
  final choices = patches.where((p) =>
      p['compatibility'] != 'manual_selection_required' ||
      p['download_url'] == null ||
      p['download_url'] == '' ||
      !patches.any((o) =>
          o['candidate_id'] == p['candidate_id'] &&
          o['compatibility'] != 'manual_selection_required' &&
          o['actions']['overwrite']['available'] == true &&
          o['download_url'] == p['download_url']));
  final groups = <String, List<Map<String, dynamic>>>{};
  for (final p in choices) {
    final key = p['candidate_id'] != null && p['candidate_id'] != ''
        ? 'candidate:${p['source_id'] ?? ''}:${p['candidate_id']}'
        : patchKey(p)!;
    (groups[key] ??= []).add(p);
  }
  return [
    for (final g in groups.entries)
      DisplayEntry.installable(g.key, {
        ...g.value.first,
        'name': candidates.where((c) => c['candidate_id'] == g.value.first['candidate_id']).firstOrNull?['patch_title'] ??
            g.value.first['name'],
      }, g.value),
    for (final c in discovery) DisplayEntry.discovery(c['candidate_id'] as String, c),
  ];
}

String languageLabel(List<dynamic>? languages) => languages == null || languages.isEmpty
    ? tr('windows.library.language_unknown')
    : languages.map((code) => switch (code) {
        'zh-CN' => tr('windows.library.language_zh_cn'),
        'zh-TW' => tr('windows.library.language_zh_tw'),
        'zh' => tr('windows.library.language_zh'),
        'en' || 'en-US' => tr('windows.library.language_en'),
        'ja' || 'ja-JP' => tr('windows.library.language_ja'),
        _ => code,
      }).join(tr('windows.library.list_separator'));

String _formatRequiredDlc(dynamic id, Map<String, dynamic> game) {
  final related = (game['related_dlc'] as List?) ?? const [];
  final installed = ((game['installed_dlc'] as List?) ?? const []).toSet();
  String? name;
  for (final item in related) {
    if (item is Map && item['appid'] == id) {
      final raw = item['name'] as String?;
      if (raw != null && raw.trim().isNotEmpty) name = raw.trim();
      break;
    }
  }
  return '${name != null ? '$name ($id)' : '$id'}${installed.contains(id) ? tr('windows.library.dlc_installed') : tr('windows.library.dlc_not_installed')}';
}

String candidateConditions(Map<String, dynamic>? candidate, {Map<String, dynamic>? game}) {
  if (candidate == null) return tr('windows.library.conditions_unknown');
  final requiresDlc = candidate['requires_dlc'] as List?;
  final separator = tr('windows.library.list_separator');
  return [
    tr(switch (candidate['variant']) {
      'base' => 'windows.library.variant_base',
      'dlc' => 'windows.library.variant_dlc',
      'demo' => 'windows.library.variant_demo',
      _ => 'windows.library.variant_unknown',
    }),
    if (requiresDlc != null && requiresDlc.isNotEmpty)
      game != null
          ? tr('windows.library.requires_dlc', {'items': requiresDlc.map((id) => _formatRequiredDlc(id, game)).join(separator)})
          : tr('windows.library.requires_dlc_unknown', {'items': requiresDlc.join(separator)}),
    if ((candidate['excludes_dlc'] as List?)?.isNotEmpty == true)
      tr('windows.library.excludes_dlc', {'items': (candidate['excludes_dlc'] as List).join(separator)}),
    if (candidate['requires_dlc'] == null && candidate['excludes_dlc'] == null) tr('windows.library.dlc_unknown'),
  ].join(' · ');
}

String statusLabel(dynamic value) {
  for (final prefix in const ['codes.workflow', 'codes.reason', 'windows.status']) {
    final key = '$prefix.$value';
    final label = tr(key);
    if (label != key) return label;
  }
  return '$value';
}

String sourceName(String? id, List<Map<String, dynamic>> sources) =>
    sources.where((s) => s['id'] == id).firstOrNull?['name'] as String? ?? id ?? tr('windows.library.source_unknown');

String formatLabel(Map<String, dynamic>? candidate, Map<String, dynamic>? patch) {
  final observed = candidate?['format_observed'], reported = candidate?['format_reported'];
  if (observed != null && observed != 'unknown') return '$observed'.toUpperCase();
  if (reported != null && reported != 'unknown') return '$reported'.toUpperCase();
  return switch (patch?['support_level']) {
    'publisher_exe' => 'EXE',
    'publisher_7z' => '7Z',
    'publisher_zip' || 'managed_zip' => 'ZIP',
    _ => tr('windows.library.format_unknown'),
  };
}
