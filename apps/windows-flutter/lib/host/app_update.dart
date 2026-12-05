import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import 'core_paths.dart';

const updateRepository = 'Mabinogi-Cichol/patchhub';
const windowsUpdateAsset = 'patchhub-windows-portable.zip';

String appUpdateErrorText(Object? error) {
  final detail = '$error';
  if (detail.contains('Application still running in target directory')) {
    return '更新目录中还有 PatchHub 进程在运行，请关闭其他 PatchHub 窗口后重试。\n$detail';
  }
  if (detail.contains('HandshakeException')) {
    return '连接更新服务时 TLS 握手中断，请检查网络连接后重试。\n$detail';
  }
  return detail;
}

class AppUpdate extends ChangeNotifier {
  AppUpdate({
    required this.directory,
    required this.current,
    required this.stateFile,
    this.checkRelease,
  });
  final Directory directory;
  final String current;
  final File stateFile;
  final Future<Map<String, dynamic>> Function()? checkRelease;
  Map<String, dynamic> data = {}, result = {'state': 'idle'};
  Future<void>? _pending;
  Timer? _timer;
  HttpClient? _download;
  bool cancelled = false;
  int bytes = 0, total = 0;
  String downloadLabel = '正在下载更新包…';
  bool get busy =>
      ['checking', 'downloading', 'applying'].contains(result['state']);
  bool get skipped => data['skipped_tag'] == result['tag'];
  bool get hasUpdate =>
      result['tag'] != null &&
      (result['newer'] == true ||
          [
            'available',
            'unavailable',
            'ready',
            'downloading',
            'applying',
          ].contains(result['state']) ||
          result['asset'] != null);
  File? package;
  Map<String, dynamic>? outcome;
  Future<void>? _initialization;

  Future<void> initialize() => _initialization ??= _initialize();

  Future<void> _initialize() async {
    final previous = File('${stateFile.parent.path}/last-update-result.json');
    if (await previous.exists()) {
      final value =
          jsonDecode(await previous.readAsString()) as Map<String, dynamic>;
      if (value['target'] == directory.path) outcome = value;
    }
    if (await stateFile.exists()) {
      try {
        data =
            jsonDecode(await stateFile.readAsString()) as Map<String, dynamic>;
      } catch (e) {
        result = {'state': 'failed', 'error': '更新记录读取失败：$e'};
        notifyListeners();
        return;
      }
    }
    result =
        (data['candidate'] as Map?)?.cast<String, dynamic>() ??
        {'state': 'idle'};
    if (result['current'] != current) {
      data.remove('last_attempt_at');
      result = {'state': 'idle', 'current': current};
    }
    await check();
    _timer = Timer.periodic(
      const Duration(hours: 1),
      (_) => unawaited(check()),
    );
  }

  Future<void> _save() async {
    await stateFile.parent.create(recursive: true);
    final temp = File('${stateFile.path}.tmp');
    await temp.writeAsString(jsonEncode(data), flush: true);
    await temp.rename(stateFile.path);
  }

  Future<Map<String, dynamic>> _query() async {
    final check = checkRelease;
    final response = check == null ? await _queryCore() : await check();
    final retryAt = response['retry_at'];
    if (retryAt == null) return response;
    data['retry_at'] = retryAt;
    return {...response}..remove('retry_at');
  }

  Future<Map<String, dynamic>> _queryCore() async {
    final process = await Process.run(
      CorePaths.resolve().binary,
      ['check_app_update', 'windows', current],
      stdoutEncoding: utf8,
      stderrEncoding: utf8,
    );
    if (process.exitCode != 0) {
      throw StateError('更新检查失败：${process.stderr}');
    }
    return jsonDecode(process.stdout as String) as Map<String, dynamic>;
  }

  Future<void> check({bool manual = false}) async {
    if (_pending != null) return _pending;
    if (['downloading', 'applying', 'ready'].contains(result['state'])) {
      return;
    }
    final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    final delta = now - (data['last_attempt_at'] as num? ?? 0);
    if (now < (data['retry_at'] as num? ?? 0) ||
        (!manual && delta >= 0 && delta < 86400)) {
      return;
    }
    _pending = _check(now);
    try {
      await _pending;
    } finally {
      _pending = null;
    }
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
      result = {
        ...result,
        'state': 'failed',
        'current': current,
        'error': '$e',
      };
    }
    data['candidate'] = result;
    try {
      await _save();
    } catch (e) {
      result = {...result, 'state': 'failed', 'error': '更新记录保存失败：$e'};
    }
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
    if (result['state'] != 'ready' || package == null) {
      throw StateError('更新包尚未准备完成');
    }
    final helper = File('${directory.path}/windows-update.ps1');
    if (!await helper.exists()) throw StateError('此构建未包含更新助手，请先手动安装支持自更新的版本');
    final work = await stateFile.parent.createTemp('transaction-');
    final downloadDirectory = package!.parent;
    await package!.rename('${work.path}/package.zip');
    package = null;
    if (await downloadDirectory.list().isEmpty) {
      await downloadDirectory.delete();
    }
    await helper.copy('${work.path}/windows-update.ps1');
    await File('${work.path}/request.json').writeAsString(
      jsonEncode({
        'target': directory.path,
        'version': (result['tag'] as String).replaceFirst(RegExp('^v'), ''),
        'sha256': result['sha256'],
      }),
      flush: true,
    );
    final process = await Process.start('powershell.exe', [
      '-NoProfile',
      '-NonInteractive',
      '-WindowStyle',
      'Hidden',
      '-ExecutionPolicy',
      'Bypass',
      '-File',
      '${work.path}/windows-update.ps1',
      '-Target',
      directory.path,
      '-Work',
      work.path,
      '-ParentId',
      '$pid',
    ]);
    final diagnostic = process.stderr.transform(utf8.decoder).join();
    unawaited(process.stdout.drain<void>());
    int? exitCode;
    unawaited(process.exitCode.then((code) => exitCode = code));
    // A normal Windows child survives its parent; drain both pipes while GUI is alive.
    while (!await File('${work.path}/prepared.json').exists()) {
      final failure = File('${stateFile.parent.path}/last-update-result.json');
      if (await failure.exists()) {
        final saved = jsonDecode(await failure.readAsString()) as Map;
        if (saved['work'] == work.path) throw StateError('${saved['error']}');
      }
      if (exitCode != null) {
        throw StateError('更新助手启动失败：$exitCode\n${await diagnostic}');
      }
      await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    return work;
  }

  Future<void> download() async {
    final candidate = Map<String, dynamic>.from(result);
    if (candidate['state'] != 'available') throw StateError('请重新检查更新');
    cancelled = false;
    bytes = 0;
    total = 0;
    downloadLabel = '正在核对发行信息…';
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
      // Freeze and revalidate asset identities before downloading executable content.
      final refreshed = await _query();
      if (refreshed['state'] != 'available') {
        throw StateError(refreshed['error'] ?? 'Release 已变化，请重新检查');
      }
      for (final key in ['release_id', 'tag']) {
        if (candidate[key] != refreshed[key]) {
          throw StateError('Release 已变化，请重新检查');
        }
      }
      for (final key in ['asset', 'sums']) {
        for (final field in [
          'id',
          'browser_download_url',
          'digest',
          'size',
          'updated_at',
        ]) {
          if (candidate[key][field] != refreshed[key]?[field]) {
            throw StateError('发行附件已变化，请重新检查');
          }
        }
      }
      for (final entry in [
        (candidate['sums'], sums),
        (candidate['asset'], target),
      ]) {
        downloadLabel = entry.$2 == sums ? '正在下载校验清单…' : '正在下载更新包…';
        bytes = 0;
        total = 0;
        notifyListeners();
        final request = await _download!.getUrl(
          Uri.parse(entry.$1['browser_download_url'] as String),
        );
        final response = await request.close();
        if (response.statusCode != 200 ||
            response.redirects.any(
              (r) => r.location.hasScheme && r.location.scheme != 'https',
            )) {
          throw HttpException('附件下载失败：${response.statusCode}');
        }
        total = response.contentLength;
        notifyListeners();
        final sink = entry.$2.openWrite();
        try {
          await for (final block in response) {
            if (cancelled) throw StateError('已取消下载');
            sink.add(block);
            bytes += block.length;
            notifyListeners();
          }
        } finally {
          await sink.close();
        }
      }
      if (cancelled) throw StateError('已取消下载');
      downloadLabel = '正在校验更新包…';
      notifyListeners();
      final lines = const LineSplitter().convert(await sums.readAsString());
      final pattern = RegExp(
        r'^([0-9a-fA-F]{64}) [ *]' + RegExp.escape(windowsUpdateAsset) + r'$',
      );
      final hashes = lines
          .map(pattern.firstMatch)
          .whereType<RegExpMatch>()
          .map((m) => m[1]!.toLowerCase())
          .toList();
      if (hashes.length != 1) throw const FormatException('校验清单缺少唯一 ZIP 哈希');
      final digest = candidate['asset']['digest'];
      if (digest != null && digest != 'sha256:${hashes.single}') {
        throw const FormatException('附件摘要与校验清单不一致');
      }
      // The trusted, already-installed helper verifies SHA-256 again before extraction.
      final verified = await Process.run(
        'powershell.exe',
        [
          '-NoProfile',
          '-NonInteractive',
          '-Command',
          r'$s=[IO.File]::OpenRead($env:PATCHHUB_UPDATE_PACKAGE); $h=[Security.Cryptography.SHA256]::Create(); try { [BitConverter]::ToString($h.ComputeHash($s)).Replace("-", "") } finally { $s.Dispose(); $h.Dispose() }',
        ],
        environment: {'PATCHHUB_UPDATE_PACKAGE': target.path},
      );
      if (verified.exitCode != 0 ||
          '${verified.stdout}'.trim().toLowerCase() != hashes.single) {
        throw const FormatException('ZIP SHA-256 不匹配');
      }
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
