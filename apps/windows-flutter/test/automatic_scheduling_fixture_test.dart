import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/process_fixture_client.dart';

class ScheduleFixtureClient extends ProcessFixtureClient {
  ScheduleFixtureClient(
    this.sources,
    this.automaticUpdates,
    Completer<void> gate,
  ) : super('normal', gate: gate);
  final List<Map<String, dynamic>> sources;
  final Map<String, dynamic> automaticUpdates;
  bool fail = false;
  List<String> pending = [];
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'list_sources') {
      if (fail) throw StateError('source read failed');
      return {
        'settings_revision': 1,
        'sources': sources,
        'automatic_updates': automaticUpdates,
      };
    }
    if (method == 'scan') {
      return {
        'settings_revision': 1,
        'installs': [],
        'diagnostics': [],
        'pending_match_instances': pending,
      };
    }
    if (method == 'list_transactions') return <Object>[];
    if (method == 'project_instances') {
      return {'settings_revision': 1, 'instances': []};
    }
    return super.call(method, args);
  }
}

void main() {
  final fixture = jsonDecode(
    File('../../packages/contracts/fixtures/automatic-source-scheduling.json')
        .readAsStringSync(),
  ) as Map<String, dynamic>;
  final sources = (fixture['sources'] as List).cast<Map<String, dynamic>>();
  final updates = <String, dynamic>{
    'on_open': [
      ...fixture['decky_open'] as List,
      {'source_id': 'running', 'force': true},
    ],
    'periodic': [
      ...fixture['periodic'] as List,
      {'source_id': 'running', 'force': false},
    ],
  };
  for (final open in [true, false]) {
    final key = open ? 'windows_open' : 'periodic';
    test(
      'shared fixture $key schedules Core eligibility and deduplicates running task',
      () async {
        final gate = Completer<void>();
        final model = AppModel(ScheduleFixtureClient(sources, updates, gate));
        final existing = model.startSource('update_source', {
          'source_id': 'running',
          'force': true,
        });
        await model.schedulerTick(onOpen: open);
        final actual = [
          for (final entry in model.tasks.sources.entries)
            if (entry.key != 'update_source:running')
              {
                'source_id': entry.value.arguments['source_id'],
                'force': entry.value.arguments['force'],
              },
        ];
        expect(actual, fixture[key]);
        expect(model.tasks.sources['update_source:running'], same(existing));
        final before = Map.of(model.tasks.sources);
        await model.schedulerTick(onOpen: open);
        expect(model.tasks.sources, before);
        gate.complete();
        await Future.wait(model.tasks.sources.values.map((task) => task.done));
        await Future<void>.delayed(Duration.zero);
        model.dispose();
      },
    );
  }
  test(
    'failed source read does not run previously returned eligibility',
    () async {
      final gate = Completer<void>();
      final client = ScheduleFixtureClient(sources, updates, gate);
      final model = AppModel(client);
      await model.loadSources();
      client.fail = true;
      await model.schedulerTick(onOpen: true);
      expect(model.tasks.sources, isEmpty);
      expect(model.sourceError, isNotNull);
      gate.complete();
      model.dispose();
    },
  );
  test(
    'scan uses Core pending instances and deduplicates active matching',
    () async {
      final gate = Completer<void>();
      final client = ScheduleFixtureClient(sources, updates, gate)
        ..pending = ['instance-a', 'instance-b'];
      final model = AppModel(client);
      await model.refresh();
      final task = model.tasks.sources['match_games:match']!;
      expect(task.arguments['instances'], ['instance-a', 'instance-b']);
      await model.refresh();
      expect(model.tasks.sources['match_games:match'], same(task));
      gate.complete();
      await task.done;
      await Future<void>.delayed(Duration.zero);
      model.dispose();
    },
  );
}
