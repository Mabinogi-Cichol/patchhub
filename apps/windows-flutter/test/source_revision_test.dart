import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';

import 'library_page_test.dart' show FixtureClient;

Map<String, dynamic> game(int revision, {String marker = 'old'}) => {
  'game': {
    'instance_id': 'one',
    'appid': 1,
    'name': 'Game',
    'availability': 'installed',
  },
  'patch_installed': false,
  'patches': <dynamic>[],
  'discovery': {
    'status': 'publisher_match',
    'candidates': [
      {'source_id': 's', 'candidate_id': marker},
    ],
    'diagnostics': [],
    'source_revisions': {'s': revision},
  },
};

class VersionClient extends FixtureClient {
  final oldProject = Completer<Object?>();
  final oldSources = Completer<Object?>();
  bool blockProject = false,
      blockSources = false,
      failSources = false,
      failProject = false;
  int projects = 0, sourceReads = 0;
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'set_source_enabled') return {'settings_revision': 2};
    if (method == 'list_sources') {
      sourceReads++;
      if (blockSources && sourceReads == 1) return oldSources.future;
      if (failSources) throw StateError('source read failed');
      return {
        'settings_revision': 2,
        'automatic_updates': {'on_open': [], 'periodic': []},
        'sources': <Object>[],
      };
    }
    if (method == 'project_instances') {
      projects++;
      if (blockProject && projects == 1) return oldProject.future;
      if (failProject) throw StateError('projection failed');
      return {
        'settings_revision': 2,
        'instances': [game(2, marker: 'new')],
      };
    }
    return super.call(method, args);
  }
}

class CleanupClient extends VersionClient {
  final scanCompleter = Completer<Object?>();
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'scan') {
      scans++;
      if (scans == 1) return scanCompleter.future;
      return {
        'settings_revision': 2,
        'pending_match_instances': <String>[],
        'installs': [game(2, marker: 'clean')],
        'diagnostics': [],
      };
    }
    if (method == 'cleanup_game_cache') return {'status': 'completed'};
    if (method == 'game_cache_status') return <String, dynamic>{};
    if (method == 'list_transactions') return <Object>[];
    return super.call(method, args);
  }
}

void main() {
  test('settings save invalidates old candidates and rejects old in-flight projection', () async {
    final client = VersionClient()..blockProject = true;
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [game(1)],
      'diagnostics': [],
    });
    model.sources = [
      {'id': 's'},
    ];
    final old = model.project({'one'});
    await model.mutate('set_source_enabled', {
      'source_id': 's',
      'enabled': false,
    });
    client.oldProject.complete({
      'settings_revision': 1,
      'instances': [game(1)],
    });
    await expectLater(old, throwsStateError);
    expect(model.settingsRevision, 2);
    expect(
      model.snapshot!.rows.single.discovery!['candidates'][0]['candidate_id'],
      'new',
    );
    model.dispose();
  });
  test('older source list cannot replace newer list', () async {
    final client = VersionClient()..blockSources = true;
    final model = AppModel(client);
    final old = model.loadSources();
    await model.loadSources();
    client.oldSources.complete({
      'settings_revision': 1,
      'sources': [
        {'id': 'stale'},
      ],
    });
    await expectLater(old, throwsStateError);
    expect(model.sources, isEmpty);
    model.dispose();
  });
  test('summary and rows retry independently after saved setting', () async {
    final client = VersionClient()
      ..failSources = true
      ..failProject = true;
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [game(1)],
      'diagnostics': [],
    });
    await model.mutate('set_source_enabled', {
      'source_id': 's',
      'enabled': false,
    });
    expect(model.stateRefreshError, isNotNull);
    expect(model.snapshot!.rows.single.discovery!['candidates'], isEmpty);
    client.failProject = false;
    await model.schedulerTick();
    expect(
      model.snapshot!.rows.single.discovery!['candidates'][0]['candidate_id'],
      'new',
    );
    expect(client.projects, 2);
    expect(model.sourceError, isNotNull);
    model.dispose();
  });
  test('older source revision cannot overwrite newer instance', () async {
    final client = VersionClient();
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [game(3, marker: 'newest')],
      'diagnostics': [],
    });
    await expectLater(model.project({'one'}), throwsStateError);
    expect(
      model.snapshot!.rows.single.discovery!['candidates'][0]['candidate_id'],
      'newest',
    );
    model.dispose();
  });
  test('source projection preserves the cached installation marker', () async {
    final client = VersionClient();
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [
        {...game(1), 'patch_installed': true},
      ],
      'diagnostics': [],
    });
    await model.project({'one'}, updateInstallation: false);
    expect(model.snapshot!.rows.single.patchInstalled, isTrue);
    expect(
      model.snapshot!.rows.single.discovery!['candidates'][0]['candidate_id'],
      'new',
    );
    model.dispose();
  });
  test('a newer source revision cannot discard the local commit', () async {
    final client = VersionClient()..blockProject = true;
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [game(3, marker: 'newest')],
      'diagnostics': [],
    });
    final projection = model.project({'one'});
    client.oldProject.complete({
      'settings_revision': 2,
      'instances': [
        {...game(2), 'patch_installed': true},
      ],
    });
    await expectLater(projection, throwsStateError);
    final row = model.snapshot!.rows.single;
    expect(row.discovery!['candidates'][0]['candidate_id'], 'newest');
    expect(row.patchInstalled, isTrue);
    model.dispose();
  });
  test(
    'game cache cleanup schedules another scan after in-flight scan',
    () async {
      final client = CleanupClient();
      final model = AppModel(client);
      final first = model.refresh();
      await model.cache.cleanupGame();
      expect(client.scans, 1);
      client.scanCompleter.complete({
        'settings_revision': 2,
        'pending_match_instances': <String>[],
        'installs': [game(1)],
        'diagnostics': [],
      });
      await first;
      for (var i = 0; i < 10 && client.scans < 2; i++) {
        await Future<void>.delayed(Duration.zero);
      }
      expect(client.scans, 2);
      expect(
        model.snapshot!.rows.single.discovery!['candidates'][0]['candidate_id'],
        'clean',
      );
      model.dispose();
    },
  );
}
