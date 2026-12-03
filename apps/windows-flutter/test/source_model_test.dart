import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import 'library_page_test.dart' show FixtureClient;
import 'support/process_fixture_client.dart';

class StartupClient extends ProcessFixtureClient {
  StartupClient() : super('normal');
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (method == 'scan') {
      return {
        'pending_match_instances': <String>[],
        'installs': [],
        'diagnostics': [],
      };
    }
    if (method == 'list_transactions') return <Map<String, dynamic>>[];
    if (method == 'list_sources') {
      return {
        'settings_revision': 1,
        'automatic_updates': {
          'on_open': [
            {'source_id': 'new', 'force': true},
          ],
          'periodic': [
            {'source_id': 'due', 'force': false},
          ],
        },
        'sources': <Map<String, dynamic>>[
          {
            'id': 'new',
            'enabled': true,
            'role': 'publisher',
            'status': 'not_refreshed',
            'interval_hours': 0,
            'next_due_at': null,
          },
          {
            'id': 'due',
            'enabled': true,
            'role': 'publisher',
            'status': 'cached',
            'interval_hours': 168,
            'next_due_at': 1,
          },
        ],
      };
    }
    return super.call(method, args);
  }
}

class SettingsClient extends FixtureClient {
  final calls = <String>[];
  bool projectFails = false;
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    calls.add(method);
    if (method == 'set_source_enabled') return {'settings_revision': 71};
    if (method == 'list_sources') {
      return {
        'settings_revision': 71,
        'automatic_updates': {'on_open': [], 'periodic': []},
        'sources': <Map<String, dynamic>>[],
      };
    }
    if (method == 'project_instances') {
      if (projectFails) throw StateError('投影读取失败');
      return {'settings_revision': 71, 'instances': []};
    }
    return super.call(method, args);
  }
}

void main() {
  test(
    'initialization forces only unrefreshed updates and reuses running tasks',
    () async {
      final model = AppModel(StartupClient());
      addTearDown(model.dispose);
      await model.initialize();
      // The immediate opening tick runs in the background.
      await Future<void>.delayed(Duration.zero);
      final initial = model.tasks.sources['update_source:new']!;
      expect(initial.arguments['force'], true);
      expect(
        model.tasks.sources['update_source:due']!.arguments['force'],
        false,
      );
      await model.schedulerTick(onOpen: true);
      expect(model.tasks.sources['update_source:new'], same(initial));
      await Future.wait(model.tasks.sources.values.map((task) => task.done));
      await Future<void>.delayed(Duration.zero);
      expect(initial.error, isNull);
      await model.schedulerTick();
      expect(model.tasks.sources['update_source:new'], same(initial));
      await Future.wait(model.tasks.sources.values.map((task) => task.done));
      await Future<void>.delayed(Duration.zero);
    },
  );
  test(
    'saved revision survives projection failure and remains visibly distinct',
    () async {
      final client = SettingsClient()..projectFails = true;
      final model = AppModel(client);
      await model.refresh();
      await model.mutate('set_source_enabled', {
        'source_id': 'publisher',
        'enabled': false,
      });
      expect(model.settingsRevision, 71);
      expect(model.stateRefreshError.toString(), contains('设置已保存'));
      await model.loadSources();
      expect(model.stateRefreshError, isNotNull);
      client.projectFails = false;
      await model.project({'one'});
      expect(model.stateRefreshError, isNull);
      model.dispose();
    },
  );
  testWidgets(
    'source cards default folded; opening and folding performs no request',
    (tester) async {
      final client = SettingsClient();
      final model = AppModel(client)
        ..sources = [
          {
            'id': 'publisher',
            'name': '测试发布方',
            'enabled': true,
            'role': 'publisher',
            'status': 'source_refreshed',
            'checked_at': null,
            'interval_hours': 0,
            'entry_count': 8,
            'complete': true,
            'cached_at': null,
            'next_due_at': null,
            'revision': 1,
            'pages': <String>[],
          },
        ];
      await tester.pumpWidget(
        PatchHubApp(
          home: Scaffold(body: GlobalSourcesPage(model: model)),
        ),
      );
      expect(find.byTooltip('启用此来源').hitTestable(), findsOneWidget);
      expect(find.text('自动更新').hitTestable(), findsNothing);
      await tester.tap(find.text('测试发布方').first);
      await tester.pumpAndSettle();
      expect(find.text('自动更新').hitTestable(), findsOneWidget);
      await tester.tap(find.text('测试发布方').first);
      await tester.pumpAndSettle();
      expect(find.text('自动更新').hitTestable(), findsNothing);
      expect(client.calls, isEmpty);
      await tester.pumpWidget(const SizedBox.shrink());
      model.dispose();
    },
  );
}
