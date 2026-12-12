import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/app_model.dart';

import 'support/process_fixture_client.dart';
import 'support/test_harness.dart';

class _ScheduleClient extends ProcessFixtureClient {
  _ScheduleClient() : super('cancel_wait');
  bool failSources = false;
  List<Map<String, dynamic>> onOpen = [], periodic = [];
  List<String> pending = [];

  @override
  Future<Object?> call(String method, [Map<String, Object?> args = const {}]) async {
    if (method == 'list_sources') {
      if (failSources) throw StateError('sources unavailable');
      return makeSourcesResponse(
        sources: [makeSource(id: 'pub')],
        onOpen: onOpen,
        periodic: periodic,
      );
    }
    if (method == 'scan') return makeScan(rows: [makeRow()], pending: pending);
    return <Object>[];
  }
}

void main() {
  test('scheduler runs core eligibility, skips on source error, and scan schedules pending matches', () async {
    final client = _ScheduleClient()
      ..onOpen = [{'source_id': 'pub', 'force': true}]
      ..pending = ['inst-1'];
    final model = AppModel(client);

    await model.refresh();
    expect(model.tasks.sources['match_games:match']?.running, isTrue);
    expect(model.tasks.sources['match_games:match']?.arguments['instances'], ['inst-1']);

    await model.schedulerTick(onOpen: true);
    final upd = model.tasks.sources['update_source:pub'];
    expect(upd?.running, isTrue);
    expect(upd?.arguments['force'], isTrue);

    // Deduplicates while running
    await model.schedulerTick(onOpen: true);
    expect(identical(model.tasks.sources['update_source:pub'], upd), isTrue);

    await model.tasks.shutdown();
    model.tasks.resume();

    // Failed source read must not reuse previous eligibility
    client.failSources = true;
    await model.schedulerTick(onOpen: true);
    expect(model.tasks.sources['update_source:pub']?.running, isFalse);
    model.dispose();
  });
}
