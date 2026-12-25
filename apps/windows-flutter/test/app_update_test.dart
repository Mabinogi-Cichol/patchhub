import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/app_update.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  test('ready package survives checks, concurrent checks coalesce, and download clears stale progress', () async {
    final root = tempTestDir('app-update-');
    var calls = 0;
    final update = AppUpdate(
      directory: root,
      current: '0.3.0',
      stateFile: File('${root.path}/state.json'),
      checkRelease: () async {
        calls++;
        await Future<void>.delayed(Duration.zero);
        throw const HttpException('offline');
      },
    );
    addTearDown(update.dispose);

    update.result = {'state': 'ready', 'tag': 'v0.4.0'};
    await update.check(manual: true);
    expect(calls, 0);
    expect(update.result['state'], 'ready');

    update.result = {...update.result, 'state': 'available'};
    final observed = <bool>[];
    update.addListener(() => observed.add(update.hasUpdate));
    await Future.wait([update.check(manual: true), update.check(manual: true)]);
    expect(calls, 1);
    expect(update.result['state'], 'failed');
    expect(update.result['tag'], 'v0.4.0');
    expect(observed, everyElement(isTrue));

    final release = Completer<Map<String, dynamic>>(), fetching = Completer<void>();
    final dlUpdate = AppUpdate(
      directory: root,
      current: '0.3.0',
      stateFile: File('${root.path}/state2.json'),
      checkRelease: () {
        fetching.complete();
        return release.future;
      },
    );
    addTearDown(dlUpdate.dispose);
    dlUpdate.result = {'state': 'available'};
    dlUpdate.bytes = 100;
    dlUpdate.total = 200;
    final dl = dlUpdate.download();
    expect(dlUpdate.bytes, 0);
    expect(dlUpdate.total, 0);
    expect(dlUpdate.downloadLabel, '正在核对发行信息…');
    await fetching.future;
    release.completeError(const HandshakeException('reset'));
    await dl;
    expect(dlUpdate.result['state'], 'failed');
    expect(dlUpdate.result['error'], contains('HandshakeException'));
  });
}
