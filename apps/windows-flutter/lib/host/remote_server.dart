import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../models/app_model.dart';
import '../models/library.dart';
import 'core_client.dart';
import 'core_task.dart';

class RemoteServer extends ChangeNotifier {
  static const preferredPort = 47625;
  RemoteServer(this.model, {Future<Uint8List> Function(String)? loadAsset}) : _loadAsset = loadAsset ?? _bundleAsset;

  final AppModel model;
  final Future<Uint8List> Function(String) _loadAsset;
  HttpServer? _server;
  Future<void>? _starting, _receiving;
  final _tasks = <String, CoreTask>{}, _installTasks = <String, CoreTask>{};
  final _games = <String, ({GameRow row, Map<String, Object?> game})>{};
  final _installCleanup = <Future<void>>{};
  int _nextGameId = 0;
  Map<String, Object?>? _installation;
  bool _staleUploadsChecked = false, _disposed = false, changing = false;
  Object? error;
  String? url, accessKey;
  int? _lastPin;

  bool get enabled => _server != null;
  Directory get _uploadDirectory => Directory('${model.client.paths.stateDirectory}/host-v3/remote-uploads');

  static Future<Uint8List> _bundleAsset(String name) async =>
      (await rootBundle.load('packages/patchhub_remote_web/dist/$name')).buffer.asUint8List();

  static Future<List<({String name, String address})>> addresses() async {
    final interfaces = await NetworkInterface.list(type: InternetAddressType.IPv4);
    final physical = (await const MethodChannel('patchhub/desktop').invokeListMethod<int>('physicalLanInterfaces'))!;
    return [
      for (final preferred in [true, false])
        for (final iface in interfaces)
          if (physical.contains(iface.index) == preferred)
            for (final addr in iface.addresses) (name: iface.name, address: addr.address),
    ];
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  void _ensureOpen(HttpServer server) {
    if (!identical(_server, server)) throw const _HttpError(409, 'remote_closed');
  }

  Future<void> start(String address, {int? port}) async {
    if (changing || enabled) throw const CoreError('remote_busy');
    changing = true;
    error = null;
    _changed();
    final op = _starting = _bind(address, port);
    try {
      await op;
    } catch (f) {
      error = f;
      rethrow;
    } finally {
      _starting = null;
      changing = false;
      _changed();
    }
  }

  Future<void> _bind(String address, int? port) async {
    final ip = InternetAddress(address);
    if (ip.type != InternetAddressType.IPv4 || ip.isMulticast || ip.address == '0.0.0.0') {
      throw const CoreError('invalid_address', '请选择本机 IPv4 地址');
    }
    HttpServer server;
    try {
      server = await HttpServer.bind(ip, port ?? preferredPort);
    } on SocketException catch (f) {
      final unavailable = Platform.isWindows ? const [10048, 10013] : const [98];
      if (port != null || !unavailable.contains(f.osError?.errorCode)) rethrow;
      server = await HttpServer.bind(ip, 0);
    }
    _server = server;
    url = 'http://${ip.address}:${server.port}';
    final random = Random.secure();
    int pin;
    do { pin = random.nextInt(1000000); } while (pin == _lastPin);
    _lastPin = pin;
    accessKey = pin.toString().padLeft(6, '0');
    server.listen((req) => unawaited(_handle(req, server)));
  }

  Future<void> stop() async {
    if (_starting case final s?) {
      try { await s; } on SocketException catch (_) {} on CoreError catch (_) {}
    }
    final server = _server, receiving = _receiving;
    _server = null;
    url = accessKey = null;
    _tasks.clear();
    _games.clear();
    _installTasks.clear();
    _installation = null;
    _changed();
    await server?.close(force: true);
    await receiving;
  }

  static const _assets = {
    '/': ('index.html', 'text/html; charset=utf-8'),
    '/index.html': ('index.html', 'text/html; charset=utf-8'),
    '/app.js': ('app.js', 'application/javascript; charset=utf-8'),
    '/style.css': ('style.css', 'text/css; charset=utf-8'),
  };
  static const _csp =
      "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; "
      "font-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";

  Future<void> _handle(HttpRequest req, HttpServer server) async {
    final res = req.response;
    res.headers
      ..set('X-Content-Type-Options', 'nosniff')
      ..set('Cache-Control', 'no-store')
      ..set('Referrer-Policy', 'no-referrer')
      ..set('Content-Security-Policy', _csp);
    try {
      final currentUrl = url;
      if (!identical(_server, server) || currentUrl == null || req.headers.value(HttpHeaders.hostHeader) != Uri.parse(currentUrl).authority) {
        throw const _HttpError(403, 'invalid_host');
      }
      final path = req.uri.path;
      if (!path.startsWith('/api/')) {
        final asset = _assets[path];
        if (req.method != 'GET' || asset == null) throw const _HttpError(404, 'not_found');
        res.headers.set(HttpHeaders.contentTypeHeader, asset.$2);
        final bytes = await _loadAsset(asset.$1);
        if (asset.$1 == 'index.html') {
          final random = Random.secure();
          final nonce = base64Url.encode(List.generate(18, (_) => random.nextInt(256)));
          res.headers.set('Content-Security-Policy', _csp.replaceFirst("style-src 'self'", "style-src 'self' 'nonce-$nonce'"));
          res.add(utf8.encode(utf8.decode(bytes).replaceFirst('__PATCHHUB_STYLE_NONCE__', nonce)));
        } else {
          res.add(bytes);
        }
      } else {
        if (req.headers.value(HttpHeaders.authorizationHeader) != 'Bearer $accessKey') throw const _HttpError(401, 'unauthorized');
        if (req.method != 'GET' && req.headers.value('Origin') != currentUrl) throw const _HttpError(403, 'invalid_origin');
        if (model.tasks.closing) throw const CoreError('app_closing');
        final value = await _api(req, server);
        res.headers.contentType = ContentType.json;
        res.write(jsonEncode(value));
      }
    } on _HttpError catch (f) {
      _writeError(res, f.status, f.code, f.detail);
    } on CoreError catch (f) {
      _writeError(res, f.code.endsWith('_busy') || f.code == 'app_closing' ? 409 : 422, f.code, f.detail);
    } on FormatException catch (f) {
      _writeError(res, 400, 'invalid_request', f.message);
    } catch (f, stack) {
      debugPrint('Remote 请求失败：$f\n$stack');
      _writeError(res, 500, 'remote_failed', '$f');
    } finally {
      try { await res.close(); } on SocketException catch (_) {} on HttpException catch (_) {}
    }
  }

  void _writeError(HttpResponse res, int status, String code, String? detail) {
    res.statusCode = status;
    res.headers.contentType = ContentType.json;
    res.write(jsonEncode({'code': code, 'detail': detail}));
  }

  Future<Map<String, dynamic>> _body(HttpRequest req, {bool allowEmpty = false}) async {
    final text = await utf8.decoder.bind(req).join();
    if (allowEmpty && text.isEmpty) return {};
    final value = jsonDecode(text);
    if (value is! Map<String, dynamic>) throw const _HttpError(400, 'invalid_request', '需要 JSON 对象');
    return value;
  }

  T _field<T>(Map<String, dynamic> body, String key) {
    final value = body[key];
    if (value is! T) throw _HttpError(400, 'invalid_request', '无效字段：$key');
    return value;
  }

  CoreTask _startUpdate(String id, bool force) {
    final task = model.startSource('update_source', {'source_id': id, 'force': force});
    _rememberTask(task);
    return task;
  }

  void _rememberTask(CoreTask task) {
    _tasks.removeWhere((_, prev) => !prev.running && prev.arguments['source_id'] == task.arguments['source_id']);
    _tasks[task.requestId] = task;
  }

  Map<String, dynamic>? _err(CoreError? e) => e == null ? null : {'code': e.code, 'detail': e.detail};

  Map<String, dynamic> _taskSnapshot(CoreTask t) => {
    'task_id': t.requestId, 'method': t.method, 'running': t.running, 'cancel_requested': t.cancelRequested,
    'progress': t.progress, 'result': t.result, 'error': _err(t.error), 'control_error': _err(t.controlError), 'diagnostics': t.diagnostics,
  };

  Future<Object?> _listGames(HttpServer server) async {
    final report = await model.client.call('scan') as Map<String, dynamic>;
    _ensureOpen(server);
    final rows = ScanSnapshot(report).rows.where((r) => r.game['availability'] == 'installed');
    final existing = {for (final e in _games.entries) e.value.row.id: e.key};
    final counts = countGamesByAppId(rows);
    _games.clear();
    for (final r in rows) {
      final appid = r.game['appid'] as int, id = existing[r.id] ?? '${++_nextGameId}';
      _games[id] = (row: r, game: {'game_id': id, 'appid': appid, 'name': r.name, if (counts[appid]! > 1) 'library': r.game['library_path']});
    }
    return {'games': [for (final e in _games.values) e.game]};
  }

  Future<Object?> _gameArtwork(Uri uri, HttpServer server) async {
    final q = uri.queryParametersAll['appids'];
    if (q == null || q.length != 1 || q.single.isEmpty) throw const _HttpError(400, 'invalid_request');
    final allowed = {for (final e in _games.values) e.game['appid'] as int};
    final appids = <int>{};
    for (final v in q.single.split(',')) {
      final appid = int.tryParse(v, radix: 10);
      if (appid == null || !RegExp(r'^[0-9]+$').hasMatch(v)) throw const _HttpError(400, 'invalid_request');
      if (!allowed.contains(appid)) throw const _HttpError(404, 'game_not_found');
      appids.add(appid);
    }
    final result = await model.client.call('steam_library_artwork', {'appids': appids.toList()});
    _ensureOpen(server);
    return result;
  }

  static final _uuid = RegExp(r'^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$');

  String _uploadId() {
    final random = Random.secure();
    final bytes = List.generate(16, (_) => random.nextInt(256));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    final h = bytes.map((v) => v.toRadixString(16).padLeft(2, '0')).join();
    return '${h.substring(0, 8)}-${h.substring(8, 12)}-${h.substring(12, 16)}-${h.substring(16, 20)}-${h.substring(20)}';
  }

  void _recordUploadFailure(HttpServer server, Map<String, Object?> identity, _HttpError err) {
    if (identical(_server, server)) {
      _installation = {...identity, 'state': 'upload_failed', 'error': {'code': err.code, 'detail': err.detail}};
    }
  }

  Future<Map<String, String>> _upload(HttpRequest req, HttpServer server, String gameId) async {
    final game = _games[gameId];
    if (game == null) throw const _HttpError(404, 'game_not_found');
    if (_receiving != null || model.tasks.installation?.running == true) throw const _HttpError(409, 'installer_busy');
    final format = req.headers.value('X-Patch-Format'), submission = req.headers.value('X-Submission-Id');
    if (req.headers.contentType?.mimeType != 'application/octet-stream' ||
        (format != 'zip' && format != 'exe') ||
        submission == null ||
        !_uuid.hasMatch(submission)) {
      throw const _HttpError(400, 'invalid_request');
    }
    final lifetime = Completer<void>();
    _receiving = lifetime.future;
    final identity = {'submission_id': submission, 'game': game.game, 'format': format};
    _installation = {...identity, 'state': 'receiving'};
    File? temporary;
    try {
      final dir = _uploadDirectory;
      await _checkUploadDirectory(dir);
      await dir.create(recursive: true);
      if (!_staleUploadsChecked) _staleUploadsChecked = await _cleanOrphanUploads(dir);
      final id = _uploadId();
      final partial = temporary = await File('${dir.path}/$id.partial').create(exclusive: true);
      await _receive(req, partial);
      final archive = temporary = await partial.rename('${dir.path}/$id.$format');
      _ensureOpen(server);
      if (model.tasks.closing) throw const _HttpError(409, 'app_closing');
      if (model.tasks.installation?.running == true) throw const _HttpError(409, 'installer_busy');
      final task = model.tasks.startInstall({
        'instance_id': game.row.id, 'local_archive': {'upload_id': id, 'format': format},
        'operation': 'overwrite', 'cleanup_policy': 'disabled',
      });
      temporary = null;
      _installTasks[task.requestId] = task;
      if (_installTasks.length > 64) _installTasks.remove(_installTasks.keys.first);
      _installation = {...identity, 'state': 'started', 'task_id': task.requestId};
      final cleanup = task.done.then((_) => _deleteUpload(archive));
      _installCleanup.add(cleanup);
      unawaited(cleanup.whenComplete(() => _installCleanup.remove(cleanup)));
      return {'task_id': task.requestId};
    } on FileSystemException catch (f) {
      final code = f.osError?.errorCode;
      final full = code == (Platform.isWindows ? 112 : 28) || (Platform.isWindows && code == 39);
      final err = _HttpError(full ? 507 : 500, full ? 'upload_storage_full' : 'storage_error', f.message);
      _recordUploadFailure(server, identity, err);
      throw err;
    } on _HttpError catch (err) {
      _recordUploadFailure(server, identity, err);
      rethrow;
    } finally {
      if (temporary != null) await _deleteUpload(temporary);
      _receiving = null;
      lifetime.complete();
    }
  }

  Future<void> _checkUploadDirectory(Directory dir) async {
    for (var cur = dir.absolute; ; cur = cur.parent) {
      final type = await FileSystemEntity.type(cur.path, followLinks: false);
      if (type != FileSystemEntityType.directory && type != FileSystemEntityType.notFound) {
        throw const _HttpError(500, 'storage_error', '暂存路径不是普通目录');
      }
      if (cur.path == cur.parent.path) break;
    }
  }

  Future<void> recoverUploads() async {
    final dir = _uploadDirectory;
    try {
      if (!await dir.exists()) return;
      await _checkUploadDirectory(dir);
      _staleUploadsChecked = await _cleanOrphanUploads(dir);
    } on IOException catch (f) {
      debugPrint('无法清理上次退出留下的 Remote 暂存文件：$f');
    } on _HttpError catch (f) {
      debugPrint('无法检查 Remote 暂存目录：${f.detail}');
    }
  }

  Future<bool> _cleanOrphanUploads(Directory dir) async {
    final leftovers = await dir
        .list(followLinks: false)
        .where((e) {
          final name = e.uri.pathSegments.last, dot = name.lastIndexOf('.');
          return e is File && dot > 0 && _uuid.hasMatch(name.substring(0, dot)) && const {'partial', 'exe', 'zip'}.contains(name.substring(dot + 1));
        })
        .cast<File>()
        .toList();
    if (leftovers.isEmpty) return true;
    if (Platform.isWindows) {
      final proc = await Process.run('tasklist.exe', ['/FO', 'CSV', '/NH']);
      if (proc.exitCode != 0 || RegExp(r'^"patchhub-(core|worker)\.exe"', caseSensitive: false, multiLine: true).hasMatch(proc.stdout as String)) {
        return false;
      }
    }
    for (final file in leftovers) {
      await _deleteUpload(file);
    }
    return true;
  }

  Future<void> _receive(HttpRequest req, File partial) async {
    final file = await partial.open(mode: FileMode.write);
    var size = 0;
    try {
      await for (final chunk in req) {
        await file.writeFrom(chunk);
        size += chunk.length;
      }
    } on HttpException {
      throw const _HttpError(400, 'upload_incomplete');
    } on SocketException {
      throw const _HttpError(400, 'upload_incomplete');
    } finally {
      await file.close();
    }
    if (size == 0 || (req.contentLength >= 0 && size != req.contentLength)) throw const _HttpError(400, 'upload_incomplete');
  }

  Future<void> _deleteUpload(File file) async {
    try { await file.delete(); } on FileSystemException catch (f) { debugPrint('Remote 暂存文件清理失败：$f'); }
  }

  Future<void> waitForInstallCleanup() => Future.wait(_installCleanup);

  Future<Object?> _api(HttpRequest req, HttpServer server) async {
    switch ((req.method, req.uri.pathSegments)) {
      case ('GET', ['api', 'games']):
        return _listGames(server);
      case ('GET', ['api', 'games', 'artwork']):
        return _gameArtwork(req.uri, server);
      case ('GET', ['api', 'games', 'installations', 'current']):
        return {'installation': _installation};
      case ('POST', ['api', 'games', final gameId, 'installations']):
        final result = await _upload(req, server, gameId);
        req.response.statusCode = HttpStatus.accepted;
        return result;
      case ('GET', ['api', 'sources']):
        await model.loadSources();
        return {'sources': model.sources, 'settings_revision': model.settingsRevision};
      case ('GET', ['api', 'script-prompt']):
        return model.client.call('get_script_source_prompt');
      case ('POST', ['api', 'sources']):
        final value = await model.mutate('import_script_source', {'api_version': 1, 'code': _field<String>(await _body(req), 'code')});
        final task = model.tasks.sources['update_source:${(value['rule'] as Map)['id']}'];
        if (task != null) {
          _rememberTask(task);
          return {...value, 'task_id': task.requestId};
        }
        return value;
      case ('POST', ['api', 'updates']):
        final body = await _body(req, allowEmpty: true);
        final force = body.containsKey('force') ? _field<bool>(body, 'force') : false;
        final targets = await model.client.call('source_update_targets', {
          'active_source_ids': [for (final t in model.tasks.sources.values) if (t.method == 'update_source' && t.running) t.arguments['source_id']],
        }) as Map<String, dynamic>;
        final tasks = [for (final id in targets['source_ids'] as List) {'source_id': id, 'task_id': _startUpdate(id as String, force).requestId}];
        return {'task_ids': [for (final t in tasks) t['task_id']], 'tasks': tasks};
      case ('DELETE', ['api', 'sources', final id]):
        final result = await model.mutate('remove_source', {'source_id': id});
        _tasks.removeWhere((_, t) => !t.running && t.arguments['source_id'] == id);
        return result;
      case ('GET', ['api', 'sources', final id, 'script']):
        return model.client.call('get_script_source', {'source_id': id});
      case ('PUT', ['api', 'sources', final id, final action]):
        final body = await _body(req);
        final (m, k, v) = switch (action) {
          'script' => ('import_script_source', 'code', _field<String>(body, 'code')),
          'enabled' => ('set_source_enabled', 'enabled', _field<bool>(body, 'enabled')),
          'name' => ('set_source_name', 'name', _field<String>(body, 'name')),
          'interval' => ('set_source_update_interval', 'interval_hours', _field<int>(body, 'interval_hours')),
          _ => throw const _HttpError(404, 'not_found'),
        };
        return model.mutate(m, {'source_id': id, k: v, if (action == 'script') 'api_version': 1});
      case ('POST', ['api', 'sources', final id, 'updates']):
        final body = await _body(req, allowEmpty: true);
        final force = body.containsKey('force') ? _field<bool>(body, 'force') : false;
        await model.loadSources();
        final source = model.sources.where((s) => s['id'] == id).firstOrNull;
        if (source == null) throw const _HttpError(404, 'source_not_found');
        if (source['role'] != 'publisher') throw const _HttpError(422, 'invalid_source_role');
        return {'task_id': _startUpdate(id, force).requestId};
      case ('GET', ['api', 'tasks', final id]) || ('POST', ['api', 'tasks', final id, 'cancel']):
        final task = _installTasks[id] ?? _tasks[id];
        if (task == null) throw const _HttpError(404, 'task_not_found');
        if (req.method == 'POST') await task.cancel();
        return _taskSnapshot(task);
      default:
        final parts = req.uri.pathSegments;
        if (parts.length >= 3 && parts[1] == 'tasks' &&
            !_installTasks.containsKey(parts[2]) && !_tasks.containsKey(parts[2])) {
          throw const _HttpError(404, 'task_not_found');
        }
        throw const _HttpError(404, 'not_found');
    }
  }

  @override
  void dispose() {
    _disposed = true;
    unawaited(stop());
    super.dispose();
  }
}

class _HttpError implements Exception {
  const _HttpError(this.status, this.code, [this.detail]);
  final int status;
  final String code;
  final String? detail;
}
