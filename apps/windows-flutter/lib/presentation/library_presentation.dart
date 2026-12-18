import 'package:flutter/material.dart';

import '../models/library.dart';
import 'patch_status_tone.dart';

String displayGamePath(String path) => path.startsWith(r'\\?\UNC\')
    ? r'\\' + path.substring(8)
    : RegExp(r'^\\\\\?\\[A-Za-z]:\\').hasMatch(path)
    ? path.substring(4)
    : path;

enum GameFilter {
  matched('有补丁', Icons.science_outlined),
  installed('已安装补丁', Icons.task_alt),
  all('全部游戏', Icons.grid_view_rounded),
  attention('需处理', Icons.error_outline);

  const GameFilter(this.label, this.icon);
  final String label;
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
  if (row.patchInstalled) return (label: '已安装补丁', tone: PatchStatusTone.success);
  if (querying) return (label: '正在查询', tone: PatchStatusTone.querying);
  if (row.patches.any((p) => p['actions']['automatic']['available'] == true)) {
    return (label: '有可用补丁', tone: PatchStatusTone.accent);
  }
  if (row.patches.isNotEmpty || (row.discovery?['candidates'] as List? ?? []).isNotEmpty) {
    return (label: '找到补丁来源', tone: row.matched ? PatchStatusTone.accent : PatchStatusTone.neutral);
  }
  return (label: '暂无补丁结果', tone: PatchStatusTone.neutral);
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
    ? '语言待确认'
    : languages.map((code) => const {
        'zh-CN': '简体中文', 'zh-TW': '繁体中文', 'zh': '中文',
        'en': '英文', 'en-US': '英文', 'ja': '日文', 'ja-JP': '日文',
      }[code] ?? code).join('、');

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
  return '${name != null ? '$name ($id)' : '$id'}${installed.contains(id) ? '（已安装）' : '（未检测到安装）'}';
}

String candidateConditions(Map<String, dynamic>? candidate, {Map<String, dynamic>? game}) {
  if (candidate == null) return '适用版本与 DLC 条件待确认';
  final requiresDlc = candidate['requires_dlc'] as List?;
  return [
    const {'base': '游戏本体', 'dlc': '扩展 / DLC', 'demo': '试玩版', 'unknown': '版本类型待确认'}[candidate['variant']] ??
        '版本类型待确认',
    if (requiresDlc != null && requiresDlc.isNotEmpty)
      game != null
          ? '需要 DLC ${requiresDlc.map((id) => _formatRequiredDlc(id, game)).join('、')}'
          : '需要 DLC ${requiresDlc.join('、')}（拥有及安装状态待确认）',
    if ((candidate['excludes_dlc'] as List?)?.isNotEmpty == true)
      '仅适用于未使用 DLC ${(candidate['excludes_dlc'] as List).join('、')} 的版本',
    if (candidate['requires_dlc'] == null && candidate['excludes_dlc'] == null) 'DLC 条件待确认',
  ].join(' · ');
}

String statusLabel(dynamic value) => const {
  'unknown': '状态未知', 'not_detected': '未检测到补丁', 'installed_managed': '已安装（托管）',
  'installed_external': '已安装（外部）', 'partial_or_conflict': '部分安装或文件冲突', 'committed': '安装完成',
  'rolled_back': '已回滚', 'needs_recovery': '需要恢复', 'planned': '已生成计划', 'applying': '正在写入',
  'backing_up': '正在备份', 'rolling_back': '正在回滚', 'failed': '未完成', 'superseded': '已被后续操作替代',
  'uninstalled': '已卸载', 'uninstalling': '正在卸载', 'pending': '尚未匹配', 'publisher_match': '索引源找到补丁',
  'fallback_match': '补查源找到补丁', 'no_match': '已启用来源中未找到补丁', 'incomplete': '来源覆盖不完整',
  'source_refreshed': '已更新', 'source_not_modified': '来源未变化', 'source_partial': '部分更新',
  'source_offline_cached': '更新失败，保留缓存', 'source_refresh_failed': '来源更新失败',
  'source_browser_verification_required': '站点请求验证尚未完成',
  'source_age_verification_required': '站点要求本人年龄确认，自动更新未完成',
  'source_browser_load_failed': '来源网页加载失败', 'source_list_missing': '未取得来源补丁列表',
  'not_refreshed': '尚未更新', 'cached': '已缓存', 'task_cancelled': '任务已取消',
  'download_cancelled': '已取消获取或校验，未执行安装',
  'cancelled_incomplete': '安装已取消，但已写入的文件未恢复。可重新安装补丁；如需恢复游戏本体，请使用 Steam 验证游戏文件。',
  'install_incomplete': '安装未完成，已写入的文件未恢复。可重新安装补丁；如需恢复游戏本体，请使用 Steam 验证游戏文件。',
  'manual_selection_required': '按所选下载项安装', 'archive_extraction': '解压覆盖到目标目录',
  'verified': '条件已核对', 'outside_japan_only': '仅适用于日本以外地区，请核对来源说明',
  'dlc_unknown': 'DLC 拥有及安装状态待确认', 'dlc_conditions_unknown': 'DLC 适用条件待确认',
  'language_unknown': '语言待确认', 'cancelled': '已取消', 'source_not_subscribed': '尚未订阅此来源',
  'source_not_enabled': '来源已停用',
}[value] ?? '$value';

String sourceName(String? id, List<Map<String, dynamic>> sources) =>
    sources.where((s) => s['id'] == id).firstOrNull?['name'] as String? ?? id ?? '未知来源';

String formatLabel(Map<String, dynamic>? candidate, Map<String, dynamic>? patch) {
  final observed = candidate?['format_observed'], reported = candidate?['format_reported'];
  if (observed != null && observed != 'unknown') return '$observed'.toUpperCase();
  if (reported != null && reported != 'unknown') return '$reported'.toUpperCase();
  return switch (patch?['support_level']) {
    'publisher_exe' => 'EXE',
    'publisher_7z' => '7Z',
    'publisher_zip' || 'managed_zip' => 'ZIP',
    _ => '格式待确认',
  };
}
