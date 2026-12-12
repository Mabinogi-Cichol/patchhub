Map<int, int> countGamesByAppId(Iterable<GameRow> rows) {
  final counts = <int, int>{};
  for (final row in rows) {
    counts.update(row.game['appid'] as int, (count) => count + 1, ifAbsent: () => 1);
  }
  return counts;
}

class GameRow {
  GameRow(this.value) {
    game = value['game'] as Map<String, dynamic>;
    patches = (value['patches'] as List).cast<Map<String, dynamic>>();
  }
  final Map<String, dynamic> value;
  late final Map<String, dynamic> game;
  late final List<Map<String, dynamic>> patches;
  String get id => game['instance_id'] as String;
  String get name {
    final localized = game['localized_name'] as String?;
    return localized != null && localized.trim().isNotEmpty
        ? localized.trim()
        : game['name'] as String;
  }

  Map<String, dynamic>? get discovery =>
      value['discovery'] as Map<String, dynamic>?;
  bool get patchInstalled => value['patch_installed'] as bool;
  bool get matched =>
      patches.isNotEmpty ||
      ((discovery?['candidates'] as List?) ?? []).any(
        (candidate) => [
          'appid',
          'verified_alias',
          'official_title',
        ].contains(candidate['match_basis']),
      );
}

class ScanSnapshot {
  ScanSnapshot(Map<String, dynamic> value)
    : rows = (value['installs'] as List)
          .map((row) => GameRow(row as Map<String, dynamic>))
          .toList(),
      diagnostics = (value['diagnostics'] as List).cast<Map<String, dynamic>>(),
      pendingMatchInstances = (value['pending_match_instances'] as List)
          .cast<String>(),
      steamLanguages = (value['steam_languages'] as Map? ?? {})
          .cast<String, String>();
  final List<GameRow> rows;
  final List<String> pendingMatchInstances;
  final List<Map<String, dynamic>> diagnostics;
  final Map<String, String> steamLanguages;

  String? steamLanguage(String root) {
    String normalize(String path) {
      var value = path
          .replaceAll('\\', '/')
          .replaceAll(RegExp(r'/+$'), '')
          .toLowerCase();
      if (value.startsWith('//?/unc/')) return '//${value.substring(8)}';
      if (value.startsWith('//?/')) value = value.substring(4);
      return value;
    }

    final target = normalize(root);
    return steamLanguages.entries
        .where((entry) => normalize(entry.key) == target)
        .firstOrNull
        ?.value;
  }
}
