import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/pages/records_page.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

import 'library_page_test.dart' show FixtureClient;

Map<String, dynamic> row(bool verified, {int? completed}) => {
  'game': {
    'instance_id': 'one',
    'appid': 1,
    'name': 'Game',
    'availability': 'installed',
  },
  'patches': <dynamic>[],
  'installation': {
    'source_patch_verified': verified,
    'local_archive': completed == null
        ? null
        : {'transaction_id': 'tx', 'completed_at': completed},
  },
};

class ConcurrentClient extends FixtureClient {
  final firstRead = Completer<Object?>();
  int reads = 0;
  int projects = 0;
  bool failRecords = false;
  final scanRead = Completer<Object?>();
  bool delayScan = false;
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'scan' && delayScan) return scanRead.future;
    if (method == 'list_sources') {
      return {
        'settings_revision': 1,
        'automatic_updates': {'on_open': [], 'periodic': []},
        'sources': <Map<String, dynamic>>[],
      };
    }
    if (method == 'list_transactions') {
      reads++;
      if (failRecords) throw StateError('records unavailable');
      if (reads == 1) return firstRead.future;
      return <Map<String, dynamic>>[];
    }
    if (method == 'project_instances') {
      projects++;
      return {
        'settings_revision': 1,
        'instances': [row(false, completed: projects)],
      };
    }
    return super.call(method, args);
  }
}

void main() {
  test(
    'installation invalidation during read schedules another pass',
    () async {
      final client = ConcurrentClient();
      final model = AppModel(client);
      model.snapshot = ScanSnapshot({
        'pending_match_instances': <String>[],
        'installs': [row(false)],
        'diagnostics': [],
      });
      final first = model.refreshInstallation({'one'});
      final second = model.refreshInstallation({'one'});
      client.firstRead.complete(<Map<String, dynamic>>[]);
      await Future.wait([first, second]);
      expect(client.reads, 2);
      expect(client.projects, 2);
      expect(model.snapshot!.rows.single.localArchive!['completed_at'], 2);
      expect(
        filterGames(model.snapshot!.rows, GameFilter.installed, ''),
        isEmpty,
      );
      model.dispose();
    },
  );
  test('record read failure does not skip projection', () async {
    final client = ConcurrentClient()..failRecords = true;
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    await model.refreshInstallation({'one'});
    expect(model.transactionError, isNotNull);
    expect(model.snapshot!.rows.single.localArchive, isNotNull);
    model.dispose();
  });
  test('older scan cannot overwrite later installation projection', () async {
    final client = ConcurrentClient()..delayScan = true;
    client.firstRead.complete(<Map<String, dynamic>>[]);
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    final scan = model.refresh();
    await model.refreshInstallation({'one'});
    client.scanRead.complete({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    await scan;
    expect(model.snapshot!.rows.single.localArchive!['completed_at'], 1);
    model.dispose();
  });
  test('missing target waits for in-flight scan and projects only present instances', () async {
    final client = ConcurrentClient()..delayScan = true;
    client.firstRead.complete(<Map<String, dynamic>>[]);
    final model = AppModel(client);
    final scan = model.refresh();
    final installation = model.refreshInstallation({'one', 'removed'});
    await Future<void>.delayed(Duration.zero);
    expect(client.projects, 0);
    client.scanRead.complete({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    await Future.wait([scan, installation]);
    expect(client.projects, 1);
    expect(model.snapshot!.rows.single.localArchive!['completed_at'], 1);
    model.dispose();
  });
  test('missing target without scan starts a library read', () async {
    final client = ConcurrentClient()..delayScan = true;
    client.firstRead.complete(<Map<String, dynamic>>[]);
    final model = AppModel(client);
    final installation = model.refreshInstallation({'one'});
    await Future<void>.delayed(Duration.zero);
    expect(model.scanning, true);
    client.scanRead.complete({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    await installation;
    expect(model.snapshot!.rows.single.localArchive!['completed_at'], 1);
    model.dispose();
  });
  test('task refresh result excludes unrelated old errors', () async {
    final client = ConcurrentClient();
    client.firstRead.complete(<Map<String, dynamic>>[]);
    final model = AppModel(client);
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [row(false)],
      'diagnostics': [],
    });
    model.transactionError = StateError('old records error');
    model.stateRefreshError = StateError('old projection error');
    final result = await model.refreshInstallation({'one'});
    expect(result.recordsError, isNull);
    expect(result.projectionError, isNull);
    model.dispose();
  });
  testWidgets('selected local transaction appears first and expanded', (
    tester,
  ) async {
    final model = AppModel(ConcurrentClient());
    model.snapshot = ScanSnapshot({
      'pending_match_instances': <String>[],
      'installs': [row(false, completed: 1)],
      'diagnostics': [],
    });
    model.transactions = [
      {
        'instance_id': 'one',
        'transaction_id': 'older',
        'release_id': 'old',
        'state': 'committed',
        'updated_at': 1,
        'created_at': 1,
        'direct': true,
      },
      {
        'instance_id': 'one',
        'transaction_id': 'tx',
        'release_id': 'local',
        'state': 'committed',
        'updated_at': 2,
        'created_at': 2,
        'direct': true,
      },
    ];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: RecordsPage(
            model: model,
            row: model.snapshot!.rows.single,
            selectedTransactionId: 'tx',
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final tiles = tester
        .widgetList<ExpansionTile>(find.byType(ExpansionTile))
        .toList();
    expect(tiles.first.initiallyExpanded, true);
    expect(find.textContaining('事务：tx'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });
}
