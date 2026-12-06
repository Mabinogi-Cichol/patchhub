import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/source_browser.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

class SourcePaths extends CorePaths {
  SourcePaths(String root, String state, this.library)
    : super(
        binary: '$root/target/release/patchhub-core.exe',
        stateDirectory: state,
      );
  final String library;
  @override
  Map<String, Object?> get host => {
    ...super.host,
    'roots': [library],
  };
}

class ObservedClient extends CoreClient {
  ObservedClient(super.paths, super.protocol);
  int browserCalls = 0;
  @override
  SourceBrowserSession openSourceBrowser(Future<void> cancelled) {
    browserCalls++;
    return ObservedBrowser(super.openSourceBrowser(cancelled));
  }
}

class ObservedBrowser implements SourceBrowserSession {
  ObservedBrowser(this.inner);
  final SourceBrowserSession inner;
  String? previous;

  @override
  Future<Map<String, dynamic>> request(Map<String, dynamic> request) async {
    final response = await inner.request(request);
    final uri = Uri.parse(response['response_url'] as String);
    final html = response['text'] as String;
    final title = RegExp(
      r'<title[^>]*>([^<]*)',
      caseSensitive: false,
    ).firstMatch(html)?.group(1)?.trim();
    final forms = RegExp(
      r'<form\b',
      caseSensitive: false,
    ).allMatches(html).length;
    final languageForms = RegExp(r'form_(en|zh_cn|zh_tw)')
        .allMatches(html)
        .length;
    final line =
        '${uri.origin}${uri.path} status=${response['status']} '
        'title=$title forms=$forms languageForms=$languageForms';
    if (line != previous) {
      debugPrint('browser ${request['method']} $line');
      previous = line;
    }
    return response;
  }

  @override
  Future<void> close() => inner.close();
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const root = String.fromEnvironment('PATCHHUB_BROWSER_ROOT');
  const evidence = String.fromEnvironment('PATCHHUB_BROWSER_EVIDENCE');
  testWidgets(
    'ordinary update and scheduler use the real background browser without manual steps',
    (tester) async {
      final library = Directory('$evidence/library');
      await Directory('${library.path}/steamapps/common/Sacrifice')
          .create(recursive: true);
      await File('${library.path}/steamapps/appmanifest_3137110.acf')
          .writeAsString(
            '"AppState" { "appid" "3137110" "name" "SACRIFICE VILLAINS" "installdir" "Sacrifice" "StateFlags" "4" }',
          );
      final paths = SourcePaths(root, '$evidence/state', library.path);
      final client = ObservedClient(paths, const WireProtocol());
      final model = AppModel(client);
      try {
        await tester.runAsync(model.loadSources);
        await tester.pumpWidget(
          PatchHubApp(
            home: Scaffold(body: GlobalSourcesPage(model: model)),
          ),
        );
        await tester.pumpAndSettle();
        await tester.tap(find.text('Shiravune'));
        await tester.pumpAndSettle();
        final button = find.text('更新来源索引').first;
        await tester.ensureVisible(button);
        await tester.tap(button);
        final ordinary = model.tasks.sources['update_source:patchmoe']!;
        await tester.runAsync(() async {
          await ordinary.done;
          await client.waitForIdle();
        });
        expect(
          ordinary.error,
          isNull,
          reason: '${ordinary.error}\n${ordinary.diagnostics}',
        );
        expect(
          ordinary.result['complete'],
          true,
          reason:
              'browser sessions: ${client.browserCalls}; result: ${ordinary.result}',
        );
        expect(find.text('在网页验证并更新'), findsNothing);

        await tester.runAsync(() async {
          await client.call('set_source_update_interval', {
            'source_id': 'patchmoe',
            'interval_hours': 1,
          });
          final statusFile = File(
            '$evidence/state/sources/rust-v1/status/patchmoe.json',
          );
          final status = jsonDecode(await statusFile.readAsString()) as Map;
          // Controlled overdue fixture; the task and website run against real time.
          status['checked_at'] =
              DateTime.now().millisecondsSinceEpoch ~/ 1000 - 7200;
          await statusFile.writeAsString(jsonEncode(status));
          await model.schedulerTick();
          final scheduled = model.tasks.sources['update_source:patchmoe']!;
          expect(identical(ordinary, scheduled), false);
          await scheduled.done;
          expect(
            scheduled.error,
            isNull,
            reason: '${scheduled.error}\n${scheduled.diagnostics}',
          );
          expect(scheduled.result['complete'], true);
          final index = jsonDecode(
            await File('$evidence/state/sources/rust-v1/index/patchmoe.json')
                .readAsString(),
          ) as Map;
          expect(index['complete'], true);
          final entry = (index['entries'] as List).cast<Map>().singleWhere(
            (entry) => entry['title'] == 'SACRIFICE VILLAINS：牺牲恶棍',
          );
          expect(entry['aliases'], contains('SACRIFICE VILLAINS'));
          final match = jsonDecode(
            await File('$evidence/state/sources/rust-v1/matches/3137110.json')
                .readAsString(),
          ) as Map;
          final candidate =
              (match['sources']['patchmoe']['candidates'] as List).single;
          expect(
            candidate['mirrors'][0]['url'],
            'https://download.patch.moe/SACRIFICE_VILLAINS_Patch.zip',
          );
          expect(candidate['match_basis'], 'official_title');
          expect(match['status'], 'publisher_match');
          await File('$evidence/result.json').writeAsString(
            jsonEncode({
              'ordinary_complete': ordinary.result['complete'],
              'scheduled_complete': scheduled.result['complete'],
              'browser_calls': client.browserCalls,
              'entries': (index['entries'] as List).length,
              'match_status': match['status'],
              'candidate_title': candidate['patch_title'],
            }),
          );
        });
      } finally {
        await tester.runAsync(model.tasks.shutdown);
        model.dispose();
      }
    },
    skip: root.isEmpty || evidence.isEmpty,
  );

  testWidgets(
    'kagura overseas refresh and one game match resolve details in the real background browser',
    (tester) async {
      const appid = 9012345;
      final library = Directory('$evidence/kagura/library');
      await Directory(
        '${library.path}/steamapps/common/ImperialKnights',
      ).create(recursive: true);
      await File(
        '${library.path}/steamapps/appmanifest_$appid.acf',
      ).writeAsString(
        '"AppState" { "appid" "$appid" "name" "Imperial Knights" "installdir" "ImperialKnights" "StateFlags" "4" }',
      );
      final state = '$evidence/kagura/state';
      final paths = SourcePaths(root, state, library.path);
      final client = ObservedClient(paths, const WireProtocol());
      final model = AppModel(client);
      try {
        await tester.runAsync(model.loadSources);
        await tester.pumpWidget(
          PatchHubApp(
            home: Scaffold(body: GlobalSourcesPage(model: model)),
          ),
        );
        await tester.pumpAndSettle();
        final card = find.text('Kagura Games 海外');
        await tester.ensureVisible(card);
        await tester.tap(card);
        await tester.pumpAndSettle();
        final button = find.text('更新来源索引').first;
        await tester.ensureVisible(button);
        await tester.tap(button);
        final update = model.tasks.sources['update_source:kagura-en']!;
        await tester.runAsync(() async {
          await update.done;
          await client.waitForIdle();
        });
        expect(
          update.error,
          isNull,
          reason: '${update.error}\n${update.diagnostics}',
        );
        expect(
          update.result['complete'],
          true,
          reason:
              'browser sessions: ${client.browserCalls}; result: ${update.result}',
        );
        final index =
            jsonDecode(
                  await File('$state/sources/rust-v1/index/kagura-en.json')
                      .readAsString(),
                )
                as Map;
        final entries = (index['entries'] as List).cast<Map>();
        expect(entries, isNotEmpty);
        expect(
          entries.map((entry) => entry['title']),
          contains('Imperial Knights Patch'),
        );
        expect(client.browserCalls, greaterThan(0));

        final scan =
            await tester.runAsync(() => client.call('scan'))
                as Map<String, dynamic>;
        final row = (scan['installs'] as List).firstWhere(
          (install) => install['game']['appid'] == appid,
        );
        final instance = row['game']['instance_id'] as String;
        final match = model.startSource('rematch_game', {
          'instance_id': instance,
        });
        await tester.runAsync(() async {
          await match.done;
          await client.waitForIdle();
        });
        expect(
          match.error,
          isNull,
          reason: '${match.error}\n${match.diagnostics}',
        );
        final record =
            jsonDecode(
                  await File('$state/sources/rust-v1/matches/$appid.json')
                      .readAsString(),
                )
                as Map;
        final kagura = (record['sources'] as Map)['kagura-en'] as Map;
        expect(
          (kagura['detail_pages'] as List),
          isNotEmpty,
          reason: 'record: $record',
        );
        final failed = (kagura['diagnostics'] as List).where(
          (diagnostic) =>
              '${diagnostic['code']}'.startsWith('source_browser') ||
              '${diagnostic['code']}'.startsWith('source_http'),
        );
        expect(failed, isEmpty, reason: 'record: $record');
        await File('$evidence/kagura/result.json').writeAsString(
          jsonEncode({
            'update_complete': update.result['complete'],
            'browser_calls': client.browserCalls,
            'entries': entries.length,
            'detail_pages': kagura['detail_pages'],
            'status': kagura['status'],
            'diagnostics': kagura['diagnostics'],
          }),
        );
      } finally {
        await tester.runAsync(model.tasks.shutdown);
        model.dispose();
      }
    },
    skip: root.isEmpty || evidence.isEmpty,
  );
}
