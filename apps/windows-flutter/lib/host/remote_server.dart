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
  RemoteServer(this.model, {Future<Uint8List> Function(String)? loadAsset})
    : _loadAsset = loadAsset ?? _bundleAsset;

  final AppModel model;
  final Future<Uint8List> Function(String) _loadAsset;
  HttpServer? _server;
  Future<void>? _starting;
  final _tasks = <String, CoreTask>{};
  final _games = <String, ({GameRow row, Map<String, Object?> game})>{};
  int _nextGameId = 0;
  final _installTasks = <String, CoreTask>{};
  final _installCleanup = <Future<void>>{};
  Map<String, Object?>? _installation;
  Future<void>? _receiving;
  bool _staleUploadsChecked = false;
  bool _disposed = false;
  bool changing = false;
  Object? error;
  String? url;
  String? accessKey;
  int? _lastPin;
  bool get enabled => _server != null;
  Directory get _uploadDirectory =>
      Directory('${model.client.paths.stateDirectory}/host-v3/remote-uploads');

  static Future<Uint8List> _bundleAsset(String name) async =>
      (await rootBundle.load('packages/patchhub_remote_web/dist/$name')).buffer
          .asUint8List();

  static Future<List<({String name, String address})>> addresses() async {
    final interfaces = await NetworkInterface.list(
      type: InternetAddressType.IPv4,
    );
    final physical = (await const MethodChannel('patchhub/desktop')
        .invokeListMethod<int>('physicalLanInterfaces'))!;
    return [
      for (final preferred in [true, false])
        for (final interface in interfaces)
          if (physical.contains(interface.index) == preferred)
            for (final address in interface.addresses)
              (name: interface.name, address: address.address),
    ];
  }

  void _changed() {
    if (!_disposed) notifyListeners();
  }

  Future<void> start(String address, {int? port}) async {
    if (changing || enabled) throw const CoreError('remote_busy');
    changing = true;
    error = null;
    _changed();
    final operation = _bind(address, port);
    _starting = operation;
    try {
      await operation;
    } catch (failure) {
      error = failure;
      rethrow;
    } finally {
      _starting = null;
      changing = false;
      _changed();
    }
  }

  Future<void> _bind(String address, int? port) async {
    final ip = InternetAddress(address);
    if (ip.type != InternetAddressType.IPv4 ||
        ip.isMulticast ||
        ip.address == '0.0.0.0') {
      throw const CoreError('invalid_address', '请选择本机 IPv4 地址');
    }
    HttpServer server;
    try {
      server = await HttpServer.bind(ip, port ?? preferredPort);
    } on SocketException catch (failure) {
      // Winsock reports WSAEACCES when another socket owns the port exclusively.
      final unavailablePort = Platform.isWindows
          ? const [10048, 10013]
          : const [98];
      if (port != null ||
          !unavailablePort.contains(failure.osError?.errorCode)) {
        rethrow;
      }
      server = await HttpServer.bind(ip, 0);
    }
    _server = server;
    url = 'http://${ip.address}:${server.port}';
    final random = Random.secure();
    int pin;
    do {
      pin = random.nextInt(1000000);
    } while (pin == _lastPin);
    _lastPin = pin;
    accessKey = pin.toString().padLeft(6, '0');
    server.listen((request) => unawaited(_handle(request, server)));
  }

  Future<void> stop() async {
    final starting = _starting;
    if (starting != null) {
      // A failed bind still leaves nothing to stop. A successful bind must be
      // closed even when shutdown races with the settings switch.
      try {
        await starting;
      } on SocketException catch (_) {
        // The bind failure is already exposed by start().
      } on CoreError catch (_) {
        // Invalid local addresses are likewise reported by start().
      }
    }
    final server = _server;
    final receiving = _receiving;
    _server = null;
    url = null;
    accessKey = null;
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
      "default-src 'self'; script-src 'self'; style-src 'self'; "
      "img-src 'self' data:; font-src 'self' data:; "
      "connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";

  Future<void> _handle(HttpRequest request, HttpServer server) async {
    final response = request.response;
    response.headers
      ..set('X-Content-Type-Options', 'nosniff')
      ..set('Cache-Control', 'no-store')
      ..set('Referrer-Policy', 'no-referrer')
      ..set('Content-Security-Policy', _csp);
    try {
      final currentUrl = url;
      if (!identical(_server, server) ||
          currentUrl == null ||
          request.headers.value(HttpHeaders.hostHeader) !=
              Uri.parse(currentUrl).authority) {
        throw const _HttpError(403, 'invalid_host');
      }
      final path = request.uri.path;
      if (!path.startsWith('/api/')) {
        final asset = _assets[path];
        if (request.method != 'GET' || asset == null) {
          throw const _HttpError(404, 'not_found');
        }
        response.headers.set(HttpHeaders.contentTypeHeader, asset.$2);
        final bytes = await _loadAsset(asset.$1);
        if (asset.$1 == 'index.html') {
          final random = Random.secure();
          final nonce = base64Url.encode(
            List.generate(18, (_) => random.nextInt(256)),
          );
          response.headers.set(
            'Content-Security-Policy',
            _csp.replaceFirst(
              "style-src 'self'",
              "style-src 'self' 'nonce-$nonce'",
            ),
          );
          response.add(
            utf8.encode(
              utf8
                  .decode(bytes)
                  .replaceFirst('__PATCHHUB_STYLE_NONCE__', nonce),
            ),
          );
        } else {
          response.add(bytes);
        }
      } else {
        if (request.headers.value(HttpHeaders.authorizationHeader) !=
            'Bearer $accessKey') {
          throw const _HttpError(401, 'unauthorized');
        }
        if (request.method != 'GET' &&
            request.headers.value('Origin') != currentUrl) {
          throw const _HttpError(403, 'invalid_origin');
        }
        if (model.tasks.closing) throw const CoreError('app_closing');
        final value = await _api(request, server);
        response.headers.contentType = ContentType.json;
        response.write(jsonEncode(value));
      }
    } on _HttpError catch (failure) {
      _writeError(response, failure.status, failure.code, failure.detail);
    } on CoreError catch (failure) {
      final busy =
          failure.code.endsWith('_busy') || failure.code == 'app_closing';
      _writeError(response, busy ? 409 : 422, failure.code, failure.detail);
    } on FormatException catch (failure) {
      _writeError(response, 400, 'invalid_request', failure.message);
    } catch (failure, stack) {
      debugPrint('Remote 请求失败：$failure\n$stack');
      _writeError(response, 500, 'remote_failed', '$failure');
    } finally {
      try {
        await response.close();
      } on SocketException catch (_) {
        // A browser can disconnect while the host operation completes.
      } on HttpException catch (_) {
        // Stopping Remote also closes active HTTP connections.
      }
    }
  }

  void _writeError(
    HttpResponse response,
    int status,
    String code,
    String? detail,
  ) {
    response.statusCode = status;
    response.headers.contentType = ContentType.json;
    response.write(jsonEncode({'code': code, 'detail': detail}));
  }

  Future<Map<String, dynamic>> _body(
    HttpRequest request, {
    bool allowEmpty = false,
  }) async {
    final text = await utf8.decoder.bind(request).join();
    if (allowEmpty && text.isEmpty) return {};
    final value = jsonDecode(text);
    if (value is! Map<String, dynamic>) {
      throw const _HttpError(400, 'invalid_request', '需要 JSON 对象');
    }
    return value;
  }

  T _field<T>(Map<String, dynamic> body, String key) {
    final value = body[key];
    if (value is! T) throw _HttpError(400, 'invalid_request', '无效字段：$key');
    return value;
  }

  CoreTask _update(String id, bool force) {
    final source = model.sources
        .where((source) => source['id'] == id)
        .firstOrNull;
    if (source == null) throw const _HttpError(404, 'source_not_found');
    if (source['role'] != 'publisher') {
      throw const _HttpError(422, 'invalid_source_role');
    }
    final task = model.startSource('update_source', {
      'source_id': id,
      'force': force,
    });
    _rememberTask(task);
    return task;
  }

  void _rememberTask(CoreTask task) {
    _tasks.removeWhere(
      (_, previous) =>
          !previous.running &&
          previous.arguments['source_id'] == task.arguments['source_id'],
    );
    _tasks[task.requestId] = task;
  }

  Map<String, dynamic>? _error(CoreError? error) =>
      error == null ? null : {'code': error.code, 'detail': error.detail};

  Map<String, dynamic> _taskSnapshot(CoreTask task) => {
    'task_id': task.requestId,
    'method': task.method,
    'running': task.running,
    'cancel_requested': task.cancelRequested,
    'progress': task.progress,
    'result': task.result,
    'error': _error(task.error),
    'control_error': _error(task.controlError),
    'diagnostics': task.diagnostics,
  };

  Future<Object?> _listGames(HttpServer server) async {
    final report = await model.client.call('scan') as Map<String, dynamic>;
    if (!identical(_server, server)) {
      throw const _HttpError(409, 'remote_closed');
    }
    final rows = ScanSnapshot(report).rows
        .where((row) => row.game['availability'] == 'installed');
    final existing = {
      for (final entry in _games.entries) entry.value.row.id: entry.key,
    };
    final counts = <int, int>{};
    for (final row in rows) {
      counts.update(
        row.game['appid'] as int,
        (count) => count + 1,
        ifAbsent: () => 1,
      );
    }
    _games.clear();
    for (final row in rows) {
      final appid = row.game['appid'] as int;
      final id = existing[row.id] ?? '${++_nextGameId}';
      _games[id] = (
        row: row,
        game: {
          'game_id': id,
          'appid': appid,
          'name': row.name,
          if (counts[appid]! > 1) 'library': row.game['library_path'],
        },
      );
    }
    return {
      'games': [for (final entry in _games.values) entry.game],
    };
  }

  Future<Object?> _gameArtwork(Uri uri, HttpServer server) async {
    final query = uri.queryParametersAll['appids'];
    if (query == null || query.length != 1 || query.single.isEmpty) {
      throw const _HttpError(400, 'invalid_request');
    }
    final allowed = {
      for (final entry in _games.values) entry.game['appid'] as int,
    };
    final appids = <int>{};
    for (final value in query.single.split(',')) {
      final appid = int.tryParse(value, radix: 10);
      if (appid == null || !RegExp(r'^[0-9]+$').hasMatch(value)) {
        throw const _HttpError(400, 'invalid_request');
      }
      if (!allowed.contains(appid)) {
        throw const _HttpError(404, 'game_not_found');
      }
      appids.add(appid);
    }
    final result = await model.client.call('steam_library_artwork', {
      'appids': appids.toList(),
    });
    if (!identical(_server, server)) {
      throw const _HttpError(409, 'remote_closed');
    }
    return result;
  }

  static final _uuid = RegExp(
    r'^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$',
  );

  String _uploadId() {
    final random = Random.secure();
    final bytes = List.generate(16, (_) => random.nextInt(256));
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    final hex = bytes
        .map((value) => value.toRadixString(16).padLeft(2, '0'))
        .join();
    return '${hex.substring(0, 8)}-${hex.substring(8, 12)}-'
        '${hex.substring(12, 16)}-${hex.substring(16, 20)}-${hex.substring(20)}';
  }

  Future<Map<String, String>> _upload(
    HttpRequest request,
    HttpServer server,
    String gameId,
  ) async {
    final game = _games[gameId];
    if (game == null) throw const _HttpError(404, 'game_not_found');
    if (_receiving != null || model.tasks.installation?.running == true) {
      throw const _HttpError(409, 'installer_busy');
    }
    final format = request.headers.value('X-Patch-Format');
    final submission = request.headers.value('X-Submission-Id');
    if (request.headers.contentType?.mimeType != 'application/octet-stream' ||
        (format != 'zip' && format != 'exe') ||
        submission == null ||
        !_uuid.hasMatch(submission)) {
      throw const _HttpError(400, 'invalid_request');
    }
    final lifetime = Completer<void>();
    _receiving = lifetime.future;
    final identity = {
      'submission_id': submission,
      'game': game.game,
      'format': format,
    };
    _installation = {...identity, 'state': 'receiving'};
    File? temporary;
    try {
      final directory = _uploadDirectory;
      await _prepareUploadDirectory(directory);
      final id = _uploadId();
      final partial = await File('${directory.path}/$id.partial')
          .create(exclusive: true);
      temporary = partial;
      await _receive(request, partial);
      final archive = await partial.rename('${directory.path}/$id.$format');
      temporary = archive;
      if (!identical(_server, server)) {
        throw const _HttpError(409, 'remote_closed');
      }
      if (model.tasks.closing) throw const _HttpError(409, 'app_closing');
      if (model.tasks.installation?.running == true) {
        throw const _HttpError(409, 'installer_busy');
      }
      final task = model.tasks.startInstall({
        'instance_id': game.row.id,
        'local_archive': {'upload_id': id, 'format': format},
        'operation': 'overwrite',
        'cleanup_policy': 'disabled',
      });
      temporary = null;
      _installTasks[task.requestId] = task;
      if (_installTasks.length > 64) {
        _installTasks.remove(_installTasks.keys.first);
      }
      _installation = {
        ...identity,
        'state': 'started',
        'task_id': task.requestId,
      };
      final cleanup = task.done.then((_) async {
        await _deleteUpload(archive);
        if (_disposed || model.tasks.closing) return;
        try {
          await model.loadTransactions();
          if (model.snapshot?.rows.any((row) => row.id == game.row.id) ==
              true) {
            await model.project({game.row.id});
          }
        } catch (failure) {
          debugPrint('Remote 安装结束后的状态刷新失败：$failure');
        }
      });
      _installCleanup.add(cleanup);
      unawaited(cleanup.whenComplete(() => _installCleanup.remove(cleanup)));
      return {'task_id': task.requestId};
    } on FileSystemException catch (failure) {
      final full =
          failure.osError?.errorCode == (Platform.isWindows ? 112 : 28) ||
          (Platform.isWindows && failure.osError?.errorCode == 39);
      final error = _HttpError(
        full ? 507 : 500,
        full ? 'upload_storage_full' : 'storage_error',
        failure.message,
      );
      if (identical(_server, server)) {
        _installation = {
          ...identity,
          'state': 'upload_failed',
          'error': {'code': error.code, 'detail': error.detail},
        };
      }
      throw error;
    } on _HttpError catch (error) {
      if (identical(_server, server)) {
        _installation = {
          ...identity,
          'state': 'upload_failed',
          'error': {'code': error.code, 'detail': error.detail},
        };
      }
      rethrow;
    } finally {
      if (temporary != null) await _deleteUpload(temporary);
      _receiving = null;
      lifetime.complete();
    }
  }

  Future<void> _checkUploadDirectory(Directory directory) async {
    for (var current = directory.absolute; ; current = current.parent) {
      final type = await FileSystemEntity.type(
        current.path,
        followLinks: false,
      );
      if (type != FileSystemEntityType.directory &&
          type != FileSystemEntityType.notFound) {
        throw const _HttpError(500, 'storage_error', '暂存路径不是普通目录');
      }
      if (current.path == current.parent.path) break;
    }
  }

  Future<void> _prepareUploadDirectory(Directory directory) async {
    await _checkUploadDirectory(directory);
    await directory.create(recursive: true);
    if (!_staleUploadsChecked) {
      _staleUploadsChecked = await _cleanOrphanUploads(directory);
    }
  }

  Future<void> recoverUploads() async {
    final directory = _uploadDirectory;
    try {
      if (!await directory.exists()) return;
      await _checkUploadDirectory(directory);
      _staleUploadsChecked = await _cleanOrphanUploads(directory);
    } on IOException catch (failure) {
      debugPrint('无法清理上次退出留下的 Remote 暂存文件：$failure');
    } on _HttpError catch (failure) {
      debugPrint('无法检查 Remote 暂存目录：${failure.detail}');
    }
  }

  Future<bool> _cleanOrphanUploads(Directory directory) async {
    final leftovers = await directory
        .list(followLinks: false)
        .where((entry) {
          final name = entry.uri.pathSegments.last;
          final dot = name.lastIndexOf('.');
          return entry is File &&
              dot > 0 &&
              _uuid.hasMatch(name.substring(0, dot)) &&
              ['partial', 'exe', 'zip'].contains(name.substring(dot + 1));
        })
        .cast<File>()
        .toList();
    if (leftovers.isEmpty) return true;
    // The previous single-instance host may have left a child finishing its
    // cancellation. Only sweep after the bundled installer processes exit.
    if (Platform.isWindows) {
      final processes = await Process.run('tasklist.exe', [
        '/FO',
        'CSV',
        '/NH',
      ]);
      if (processes.exitCode != 0 ||
          RegExp(
            r'^"patchhub-(core|worker)\.exe"',
            caseSensitive: false,
            multiLine: true,
          ).hasMatch(processes.stdout as String)) {
        return false;
      }
    }
    for (final leftover in leftovers) {
      await _deleteUpload(leftover);
    }
    return true;
  }

  Future<void> _receive(HttpRequest request, File partial) async {
    final file = await partial.open(mode: FileMode.write);
    var size = 0;
    try {
      await for (final chunk in request) {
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
    if (size == 0 ||
        (request.contentLength >= 0 && size != request.contentLength)) {
      throw const _HttpError(400, 'upload_incomplete');
    }
  }

  Future<void> _deleteUpload(File file) async {
    try {
      await file.delete();
    } on FileSystemException catch (failure) {
      debugPrint('Remote 暂存文件清理失败：$failure');
    }
  }

  Future<void> waitForInstallCleanup() => Future.wait(_installCleanup);

  Future<Object?> _api(HttpRequest request, HttpServer server) async {
    final parts = request.uri.pathSegments;
    final method = request.method;
    if (parts.length == 2) {
      switch ((method, parts[1])) {
        case ('GET', 'games'):
          return _listGames(server);
        case ('GET', 'sources'):
          await model.loadSources();
          return {
            'sources': model.sources,
            'settings_revision': model.settingsRevision,
          };
        case ('GET', 'script-prompt'):
          return model.client.call('get_script_source_prompt');
        case ('POST', 'sources'):
          final body = await _body(request);
          final value = await model.mutate('import_script_source', {
            'api_version': 1,
            'code': _field<String>(body, 'code'),
          });
          final id = (value['rule'] as Map)['id'];
          final task = model.tasks.sources['update_source:$id'];
          if (task != null) {
            _rememberTask(task);
            return {...value, 'task_id': task.requestId};
          }
          return value;
        case ('POST', 'updates'):
          final body = await _body(request, allowEmpty: true);
          final force = body.containsKey('force')
              ? _field<bool>(body, 'force')
              : false;
          await model.loadSources();
          final tasks = [
            for (final source in model.sources)
              if (source['enabled'] == true &&
                  source['role'] == 'publisher' &&
                  model
                          .tasks
                          .sources['update_source:${source['id']}']
                          ?.running !=
                      true)
                {
                  'source_id': source['id'],
                  'task_id': _update(source['id'] as String, force).requestId,
                },
          ];
          return {
            'task_ids': [for (final task in tasks) task['task_id']],
            'tasks': tasks,
          };
      }
    }
    if (method == 'GET' &&
        parts.length == 3 &&
        parts[1] == 'games' &&
        parts[2] == 'artwork') {
      return _gameArtwork(request.uri, server);
    }
    if (parts.length == 4 && parts[1] == 'games') {
      if (method == 'GET' &&
          parts[2] == 'installations' &&
          parts[3] == 'current') {
        return {'installation': _installation};
      }
      if (method == 'POST' && parts[3] == 'installations') {
        final result = await _upload(request, server, parts[2]);
        request.response.statusCode = HttpStatus.accepted;
        return result;
      }
    }
    if (parts.length >= 3 && parts[1] == 'sources') {
      final id = parts[2];
      if (parts.length == 3 && method == 'DELETE') {
        final result = await model.mutate('remove_source', {'source_id': id});
        _tasks.removeWhere(
          (_, task) => !task.running && task.arguments['source_id'] == id,
        );
        return result;
      }
      if (parts.length == 4) {
        final action = parts[3];
        if (method == 'GET' && action == 'script') {
          return model.client.call('get_script_source', {'source_id': id});
        }
        if (method == 'PUT') {
          final body = await _body(request);
          final (coreMethod, key, value) = switch (action) {
            'script' => (
              'import_script_source',
              'code',
              _field<String>(body, 'code'),
            ),
            'enabled' => (
              'set_source_enabled',
              'enabled',
              _field<bool>(body, 'enabled'),
            ),
            'name' => ('set_source_name', 'name', _field<String>(body, 'name')),
            'interval' => (
              'set_source_update_interval',
              'interval_hours',
              _field<int>(body, 'interval_hours'),
            ),
            _ => throw const _HttpError(404, 'not_found'),
          };
          return model.mutate(coreMethod, {
            'source_id': id,
            key: value,
            if (action == 'script') 'api_version': 1,
          });
        }
        if (method == 'POST' && action == 'updates') {
          final body = await _body(request, allowEmpty: true);
          final force = body.containsKey('force')
              ? _field<bool>(body, 'force')
              : false;
          await model.loadSources();
          return {'task_id': _update(id, force).requestId};
        }
      }
    }
    if (parts.length >= 3 && parts[1] == 'tasks') {
      final task = _installTasks[parts[2]] ?? _tasks[parts[2]];
      if (task == null) throw const _HttpError(404, 'task_not_found');
      if (parts.length == 3 && method == 'GET') {
        return _taskSnapshot(task);
      }
      if (parts.length == 4 && parts[3] == 'cancel' && method == 'POST') {
        await task.cancel();
        return _taskSnapshot(task);
      }
    }
    throw const _HttpError(404, 'not_found');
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
