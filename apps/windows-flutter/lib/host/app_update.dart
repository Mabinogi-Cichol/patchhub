import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../i18n/app_i18n.dart';
import 'core_paths.dart';

const updateRepository = 'Mabinogi-Cichol/patchhub';
const windowsUpdateAsset = 'patchhub-windows-portable.zip';

String appUpdateErrorText(Object? error) {
  final d = '$error';
  if (d.contains('Application still running in target directory')) {
    return tr('windows.appUpdate.running', {'value': d});
  }
  if (d.contains('HandshakeException')) return tr('windows.appUpdate.tls', {'value': d});
  return d;
}

class AppUpdate extends ChangeNotifier {
  AppUpdate({required this.directory, required this.current, required this.stateFile, this.checkRelease});
  final Directory directory;
  final String current;
  final File stateFile;
  final Future<Map<String, dynamic>> Function()? checkRelease;
  Map<String, dynamic> data = {}, result = {'state': 'idle'};
  Future<void>? _pending, _initialization;
  Timer? _timer;
  HttpClient? _download;
  bool cancelled = false;
  int bytes = 0, total = 0;
  String Function() _downloadLabel = () => tr('windows.appUpdate.downloadingPackage');
  String get downloadLabel => _downloadLabel();
  set downloadLabel(String label) => _downloadLabel = () => label;
  File? package;
  Map<String, dynamic>? outcome;

  bool get busy => const {'checking', 'downloading', 'applying'}.contains(result['state']);
  bool get skipped => data['skipped_tag'] == result['tag'];
  bool get hasUpdate =>
      result['tag'] != null &&
      (result['newer'] == true ||
          const {'available', 'unavailable', 'ready', 'downloading', 'applying'}.contains(result['state']) ||
          result['asset'] != null);

  Future<void> initialize() => _initialization ??= _initialize();

  Future<void> _initialize() async {
    final prev = File('${stateFile.parent.path}/last-update-result.json');
    if (await prev.exists()) {
      final v = jsonDecode(await prev.readAsString()) as Map<String, dynamic>;
      if (v['target'] == directory.path) outcome = v;
    }
    if (await stateFile.exists()) {
      try {
        data = jsonDecode(await stateFile.readAsString()) as Map<String, dynamic>;
      } catch (e) {
        result = {'state': 'failed', 'error': tr('windows.appUpdate.readFailed', {'value': e})};
        notifyListeners();
        return;
      }
    }
    result = (data['candidate'] as Map?)?.cast<String, dynamic>() ?? {'state': 'idle'};
    if (result['current'] != current) {
      data.remove('last_attempt_at');
      result = {'state': 'idle', 'current': current};
    }
    await check();
    _timer = Timer.periodic(const Duration(hours: 1), (_) => unawaited(check()));
  }

  Future<void> _save() async {
    await stateFile.parent.create(recursive: true);
    final temp = File('${stateFile.path}.tmp');
    await temp.writeAsString(jsonEncode(data), flush: true);
    await temp.rename(stateFile.path);
  }

  Future<Map<String, dynamic>> _query() async {
    final res = checkRelease != null ? await checkRelease!() : await _queryCore();
    final retryAt = res['retry_at'];
    if (retryAt == null) return res;
    data['retry_at'] = retryAt;
    return {...res}..remove('retry_at');
  }

  Future<Map<String, dynamic>> _queryCore() async {
    final p = await Process.run(CorePaths.resolve().binary, ['check_app_update', 'windows', current], stdoutEncoding: utf8, stderrEncoding: utf8);
    if (p.exitCode != 0) throw StateError(tr('windows.appUpdate.checkFailed', {'value': p.stderr}));
    return jsonDecode(p.stdout as String) as Map<String, dynamic>;
  }

  Future<void> check({bool manual = false}) async {
    if (_pending != null || const {'downloading', 'applying', 'ready'}.contains(result['state'])) return _pending;
    final now = DateTime.now().millisecondsSinceEpoch ~/ 1000, delta = now - (data['last_attempt_at'] as num? ?? 0);
    if (now < (data['retry_at'] as num? ?? 0) || (!manual && delta >= 0 && delta < 86400)) return;
    _pending = _check(now);
    try { await _pending; } finally { _pending = null; }
  }

  Future<void> _check(int now) async {
    data['last_attempt_at'] = now;
    result = {...result, 'newer': hasUpdate, 'state': 'checking'};
    notifyListeners();
    try {
      final fresh = await _query();
      if (fresh['state'] == 'failed') {
        result = {...result, ...fresh};
      } else {
        result = fresh;
        data['last_success_at'] = now;
        data.remove('retry_at');
      }
    } catch (e) {
      result = {...result, 'state': 'failed', 'current': current, 'error': '$e'};
    }
    data['candidate'] = result;
    try { await _save(); } catch (e) { result = {...result, 'state': 'failed', 'error': tr('windows.appUpdate.saveFailed', {'value': e})}; }
    notifyListeners();
  }

  Future<void> skip() async {
    data['skipped_tag'] = result['tag'];
    await _save();
    notifyListeners();
  }

  void recordApplyFailure(Object error) {
    result = {...result, 'state': 'failed', 'error': '$error'};
    notifyListeners();
  }

  void cancelDownload() {
    cancelled = true;
    _download?.close(force: true);
  }

  Future<Directory> prepare() async {
    if (result['state'] != 'ready' || package == null) throw StateError(tr('windows.appUpdate.notReady'));
    final helper = File('${directory.path}/windows-update.ps1');
    if (!await helper.exists()) throw StateError(tr('windows.appUpdate.helperMissing'));
    final work = await stateFile.parent.createTemp('transaction-'), downloadDir = package!.parent;
    await package!.rename('${work.path}/package.zip');
    package = null;
    if (await downloadDir.list().isEmpty) await downloadDir.delete();
    await helper.copy('${work.path}/windows-update.ps1');
    await File('${work.path}/request.json').writeAsString(
      jsonEncode({'target': directory.path, 'version': (result['tag'] as String).replaceFirst(RegExp('^v'), ''), 'sha256': result['sha256']}),
      flush: true,
    );
    final p = await Process.start('powershell.exe', [
      '-NoProfile', '-NonInteractive', '-WindowStyle', 'Hidden', '-ExecutionPolicy', 'Bypass',
      '-File', '${work.path}/windows-update.ps1', '-Target', directory.path, '-Work', work.path, '-ParentId', '$pid',
    ]);
    final diag = p.stderr.transform(utf8.decoder).join();
    unawaited(p.stdout.drain<void>());
    int? exitCode;
    unawaited(p.exitCode.then((c) => exitCode = c));
    while (!await File('${work.path}/prepared.json').exists()) {
      final failure = File('${stateFile.parent.path}/last-update-result.json');
      if (await failure.exists()) {
        final saved = jsonDecode(await failure.readAsString()) as Map;
        if (saved['work'] == work.path) throw StateError('${saved['error']}');
      }
      if (exitCode != null) throw StateError(tr('windows.appUpdate.helperFailed', {'code': exitCode, 'detail': await diag}));
      await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    return work;
  }

  Future<void> download() async {
    final candidate = Map<String, dynamic>.from(result);
    if (candidate['state'] != 'available') throw StateError(tr('windows.appUpdate.recheckUpdate'));
    cancelled = false;
    bytes = total = 0;
    _downloadLabel = () => tr('windows.appUpdate.checkingReleaseInfo');
    package = null;
    result = {...candidate, 'state': 'downloading'};
    notifyListeners();
    Directory? work;
    File? target, sums;
    try {
      await stateFile.parent.create(recursive: true);
      work = await stateFile.parent.createTemp('download-');
      target = File('${work.path}/package.zip');
      sums = File('${work.path}/SHA256SUMS.txt');
      _download = HttpClient();
      final refreshed = await _query();
      if (refreshed['state'] != 'available') throw StateError(refreshed['error'] ?? tr('windows.appUpdate.releaseChanged'));
      if (['release_id', 'tag'].any((k) => candidate[k] != refreshed[k])) throw StateError(tr('windows.appUpdate.releaseChanged'));
      for (final k in ['asset', 'sums']) {
        if (['id', 'browser_download_url', 'digest', 'size', 'updated_at'].any((f) => candidate[k][f] != refreshed[k]?[f])) {
          throw StateError(tr('windows.appUpdate.assetChanged'));
        }
      }
      for (final (meta, dest, label) in [(candidate['sums'], sums, 'windows.appUpdate.downloadingSums'), (candidate['asset'], target, 'windows.appUpdate.downloadingPackage')]) {
        _downloadLabel = () => tr(label);
        bytes = total = 0;
        notifyListeners();
        final res = await (await _download!.getUrl(Uri.parse(meta['browser_download_url'] as String))).close();
        if (res.statusCode != 200 || res.redirects.any((r) => r.location.hasScheme && r.location.scheme != 'https')) {
          throw HttpException(tr('windows.appUpdate.assetFailed', {'value': res.statusCode}));
        }
        total = res.contentLength;
        notifyListeners();
        final sink = dest.openWrite();
        try {
          await for (final block in res) {
            if (cancelled) throw StateError(tr('windows.appUpdate.downloadCancelled'));
            sink.add(block);
            bytes += block.length;
            notifyListeners();
          }
        } finally {
          await sink.close();
        }
      }
      if (cancelled) throw StateError(tr('windows.appUpdate.downloadCancelled'));
      _downloadLabel = () => tr('windows.appUpdate.verifying');
      notifyListeners();
      final pattern = RegExp(r'^([0-9a-fA-F]{64}) [ *]' + RegExp.escape(windowsUpdateAsset) + r'$');
      final hashes = const LineSplitter().convert(await sums.readAsString()).map(pattern.firstMatch).whereType<RegExpMatch>().map((m) => m[1]!.toLowerCase()).toList();
      if (hashes.length != 1) throw FormatException(tr('windows.appUpdate.missingHash'));
      if (candidate['asset']['digest'] != null && candidate['asset']['digest'] != 'sha256:${hashes.single}') {
        throw FormatException(tr('windows.appUpdate.digestMismatch'));
      }
      final verified = await Process.run(
        'powershell.exe',
        ['-NoProfile', '-NonInteractive', '-Command', r'$s=[IO.File]::OpenRead($env:PATCHHUB_UPDATE_PACKAGE); $h=[Security.Cryptography.SHA256]::Create(); try { [BitConverter]::ToString($h.ComputeHash($s)).Replace("-", "") } finally { $s.Dispose(); $h.Dispose() }'],
        environment: {'PATCHHUB_UPDATE_PACKAGE': target.path},
      );
      if (verified.exitCode != 0 || '${verified.stdout}'.trim().toLowerCase() != hashes.single) throw FormatException(tr('windows.appUpdate.hashMismatch'));
      package = target;
      result = {...candidate, 'state': 'ready', 'sha256': hashes.single};
    } catch (e) {
      if (target != null && await target.exists()) await target.delete();
      result = {...candidate, 'state': 'failed', 'error': '$e'};
    } finally {
      _download?.close(force: true);
      _download = null;
      if (sums != null && await sums.exists()) await sums.delete();
      if (work != null && await work.list().isEmpty) await work.delete();
      notifyListeners();
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _download?.close(force: true);
    super.dispose();
  }
}
