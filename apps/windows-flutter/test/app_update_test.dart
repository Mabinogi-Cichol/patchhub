import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/app_update.dart';

void main() {
  test(
    'ready package survives checks and known version survives a failed recheck',
    () async {
      final root = Directory.systemTemp.createTempSync('app-update-settings-');
      var calls = 0;
      final update = AppUpdate(
        directory: root,
        current: '0.3.0',
        stateFile: File('${root.path}/state.json'),
        checkRelease: () async {
          calls++;
          throw const HttpException('offline');
        },
      );
      try {
        update.result = {'state': 'ready', 'tag': 'v0.4.0'};
        await update.check(manual: true);
        expect(calls, 0);
        expect(update.result['state'], 'ready');
        update.result = {...update.result, 'state': 'available'};
        final observed = <bool>[];
        update.addListener(() => observed.add(update.hasUpdate));
        await update.check(manual: true);
        expect(update.result['state'], 'failed');
        expect(update.result['tag'], 'v0.4.0');
        expect(observed, everyElement(isTrue));
      } finally {
        update.dispose();
        root.deleteSync(recursive: true);
      }
    },
  );

  test('concurrent checks coalesce and failures remain visible', () async {
    final root = Directory.systemTemp.createTempSync('app-update-');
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
    try {
      await Future.wait([
        update.check(manual: true),
        update.check(manual: true),
      ]);
      expect(calls, 1);
      expect(update.result['state'], 'failed');
      await update.check();
      expect(calls, 1);
    } finally {
      update.dispose();
      root.deleteSync(recursive: true);
    }
  });

  test(
    'new download clears stale progress before release revalidation',
    () async {
      final root = Directory.systemTemp.createTempSync('app-update-');
      final release = Completer<Map<String, dynamic>>();
      final fetching = Completer<void>();
      final update = AppUpdate(
        directory: root,
        current: '0.3.0',
        stateFile: File('${root.path}/state.json'),
        checkRelease: () {
          fetching.complete();
          return release.future;
        },
      );
      try {
        update.result = {'state': 'available'};
        update.bytes = 100;
        update.total = 200;
        final download = update.download();
        expect(update.bytes, 0);
        expect(update.total, 0);
        expect(update.downloadLabel, '正在核对发行信息…');
        await fetching.future;
        release.completeError(
          const HandshakeException('Connection terminated during handshake'),
        );
        await download;
        expect(update.result['state'], 'failed');
        expect(update.result['error'], contains('HandshakeException'));
      } finally {
        update.dispose();
        root.deleteSync(recursive: true);
      }
    },
  );
}
