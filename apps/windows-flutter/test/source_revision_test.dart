import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';

import 'support/test_harness.dart';

Map<String, dynamic> _game(int rev, {String marker = 'old', bool installed = false}) => makeRow(
  id: 'one',
  appid: 1,
  name: 'Game',
  patchInstalled: installed,
  discovery: {
    'status': 'publisher_match',
    'candidates': [{'source_id': 's', 'candidate_id': marker}],
    'diagnostics': [],
    'source_revisions': {'s': rev},
  },
);

void main() {
  test('settings save invalidates old candidates and rejects old in-flight projection', () async {
    final oldProject = Completer<Object?>();
    var projects = 0;
    final client = StubCoreClient(
      onCall: (m, _) {
        if (m == 'set_source_enabled') return {'settings_revision': 2};
        if (m == 'list_sources') return makeSourcesResponse(revision: 2);
        if (m == 'project_instances') {
          return ++projects == 1
              ? oldProject.future
              : {'settings_revision': 2, 'instances': [_game(2, marker: 'new')]};
        }
        return makeScan();
      },
    );
    final model = AppModel(client)
      ..snapshot = ScanSnapshot(makeScan(rows: [_game(1)]))
      ..sources = [{'id': 's'}];
    final stale = model.project({'one'});
    await model.mutate('set_source_enabled', {'source_id': 's', 'enabled': false});
    oldProject.complete({'settings_revision': 1, 'instances': [_game(1)]});
    await expectLater(stale, throwsStateError);
    expect((model.snapshot!.rows.single.discovery!['candidates'] as List).single['candidate_id'], 'new');
    model.dispose();
  });

  test('older source list and older source revision cannot overwrite newer state', () async {
    final oldSources = Completer<Object?>();
    var sourceReads = 0;
    var projectRev = 1;
    final client = StubCoreClient(
      onCall: (m, _) {
        if (m == 'list_sources') {
          return ++sourceReads == 1 ? oldSources.future : makeSourcesResponse(revision: 2);
        }
        if (m == 'project_instances') {
          return {'settings_revision': 2, 'instances': [_game(projectRev, marker: 'r$projectRev')]};
        }
        return makeScan();
      },
    );
    final model = AppModel(client)
      ..snapshot = ScanSnapshot(makeScan(rows: [_game(2, marker: 'latest', installed: true)]));
    final first = model.loadSources();
    await model.loadSources();
    oldSources.complete(makeSourcesResponse(revision: 1));
    await expectLater(first, throwsStateError);

    // Older source revision rejected
    await expectLater(model.project({'one'}, updateInstallation: false), throwsStateError);
    expect((model.snapshot!.rows.single.discovery!['candidates'] as List).single['candidate_id'], 'latest');

    // Source projection with updateInstallation=false preserves cached installation marker
    projectRev = 3;
    await model.project({'one'}, updateInstallation: false);
    expect(model.snapshot!.rows.single.patchInstalled, isTrue);
    expect((model.snapshot!.rows.single.discovery!['candidates'] as List).single['candidate_id'], 'r3');
    model.dispose();
  });

  test('summary and rows retry independently; game cache cleanup schedules follow-up scan', () async {
    final firstScan = Completer<Object?>();
    var scans = 0;
    var failProject = true;
    final client = StubCoreClient(
      onCall: (m, _) {
        if (m == 'set_source_enabled') return {'settings_revision': 2};
        if (m == 'list_sources') return makeSourcesResponse(revision: 2);
        if (m == 'project_instances') {
          if (failProject) throw StateError('proj fail');
          return {'settings_revision': 2, 'instances': [_game(2, marker: 'ok')]};
        }
        if (m == 'scan') {
          return ++scans == 1 ? firstScan.future : makeScan(rows: [_game(2, marker: 'clean')], settingsRevision: 2);
        }
        if (m == 'cleanup_game_cache') return {'status': 'completed'};
        if (m == 'game_cache_status') return <String, dynamic>{};
        return <Object>[];
      },
    );
    final model = AppModel(client)..snapshot = ScanSnapshot(makeScan(rows: [_game(1)]));
    await model.mutate('set_source_enabled', {'source_id': 's', 'enabled': false});
    expect(model.stateRefreshError, isNotNull);
    failProject = false;
    await model.schedulerTick();
    expect(model.stateRefreshError, isNull);

    final scanFuture = model.refresh();
    await model.cache.cleanupGame();
    firstScan.complete(makeScan(rows: [_game(1)], settingsRevision: 1));
    await scanFuture;
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(scans, 2);
    model.dispose();
  });
}
