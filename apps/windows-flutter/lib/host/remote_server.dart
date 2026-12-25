import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../i18n/app_i18n.dart';
import '../models/app_model.dart';
import 'core_client.dart';

typedef RemoteCommandTransport = Future<Map<String, dynamic>> Function(Map<String, Object?> cmd);

class RemoteServer extends ChangeNotifier {
  static const preferredPort = 47625;
  RemoteServer(this.model, {Future<Uint8List> Function(String)? loadAsset, this.transport})
      : _loadAsset = loadAsset ?? _bundleAsset;

  final AppModel model;
  final Future<Uint8List> Function(String) _loadAsset;
  final RemoteCommandTransport? transport;
  Process? _proc;
  StreamSubscription<String>? _stdoutSub;
  final _pending = <int, Completer<Map<String, dynamic>>>{};
  int _nextId = 0;
  Future<void>? _starting;
  bool _enabled = false, _disposed = false, changing = false;
  Object? error;
  String? url, accessKey;

  bool get enabled => _enabled;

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

  Future<Map<String, dynamic>> _send(Map<String, Object?> cmd) async {
    if (transport != null) return transport!(cmd);
    final proc = _proc ?? await _spawn();
    final id = ++_nextId;
    final completer = Completer<Map<String, dynamic>>();
    _pending[id] = completer;
    proc.stdin.writeln(jsonEncode({...cmd, 'id': id}));
    await proc.stdin.flush();
    final resp = await completer.future;
    if (resp['ok'] != true) {
      final err = resp['error'] as Map<String, dynamic>?;
      throw CoreError((err?['code'] as String?) ?? 'remote_failed', err?['detail'] as String?);
    }
    return (resp['result'] as Map<String, dynamic>?) ?? const {};
  }

  Future<Process> _spawn() async {
    final proc = _proc = await model.client.startProcess('remote-serve');
    _stdoutSub = proc.stdout.transform(utf8.decoder).transform(const LineSplitter()).listen((line) {
      if (line.trim().isEmpty) return;
      final msg = jsonDecode(line) as Map<String, dynamic>;
      final id = msg['id'];
      if (id is int) {
        _pending.remove(id)?.complete(msg);
      } else if (msg['event'] == 'sources_changed' && !_disposed) {
        unawaited(model.loadSources());
      }
    }, onDone: () {
      for (final c in _pending.values) {
        if (!c.isCompleted) c.completeError(const CoreError('remote_closed'));
      }
      _pending.clear();
      if (identical(_proc, proc)) {
        _proc = null;
        _enabled = false;
        url = accessKey = null;
        _changed();
      }
    });
    unawaited(proc.stderr.drain<void>());
    return proc;
  }

  Future<String> _resolveAssetsDir() async {
    final exeDir = File(Platform.resolvedExecutable).parent.path;
    for (final candidate in [
      '$exeDir/data/flutter_assets/packages/patchhub_remote_web/dist',
      '../remote-web/dist',
    ]) {
      final dir = Directory(candidate);
      if (await File('${dir.path}/index.html').exists()) return dir.absolute.path;
    }
    final base = model.client.paths.stateDirectory;
    final dir = base.isNotEmpty
        ? Directory('$base/host-v3/remote-assets')
        : await Directory.systemTemp.createTemp('patchhub-remote-assets-');
    await dir.create(recursive: true);
    for (final name in const ['index.html', 'app.js', 'style.css']) {
      await File('${dir.path}/$name').writeAsBytes(await _loadAsset(name), flush: true);
    }
    return dir.path;
  }

  void _syncGate() {
    if (_proc == null && transport == null) return;
    unawaited(_send({
      'cmd': 'set_gate',
      'closing': model.tasks.closing,
      'host_install_busy': model.tasks.installation?.running == true,
    }).catchError((_) => const <String, dynamic>{}));
  }

  Future<void> start(String address, {int? port}) async {
    if (changing || enabled) throw const CoreError('remote_busy');
    changing = true;
    error = null;
    _changed();
    final op = _starting = _doStart(address, port);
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

  Future<void> _doStart(String address, int? port) async {
    final ip = InternetAddress.tryParse(address);
    if (ip == null || ip.type != InternetAddressType.IPv4 || ip.isMulticast || ip.address == '0.0.0.0') {
      throw CoreError('invalid_address', tr('windows.remote.invalidAddress'));
    }
    final assetsDir = transport != null ? '' : await _resolveAssetsDir();
    final res = await _send({
      'cmd': 'start',
      'address': ip.address,
      'port': ?port,
      'assets_dir': assetsDir,
      'host': model.client.paths.host,
    });
    _enabled = res['enabled'] == true;
    url = res['url'] as String?;
    accessKey = res['access_key'] as String?;
    model.tasks.addListener(_syncGate);
    _syncGate();
  }

  Future<void> stop() async {
    if (_starting case final s?) {
      try { await s; } catch (_) {}
    }
    model.tasks.removeListener(_syncGate);
    final proc = _proc;
    _proc = null;
    _enabled = false;
    url = accessKey = null;
    _changed();
    if (transport != null) {
      try { await transport!({'cmd': 'stop'}); } catch (_) {}
    } else if (proc != null) {
      try { proc.stdin.writeln('{"cmd":"stop"}'); await proc.stdin.close(); } catch (_) {}
      await _stdoutSub?.cancel();
      _stdoutSub = null;
      try { await proc.exitCode.timeout(const Duration(seconds: 2)); } catch (_) { proc.kill(); }
    }
  }

  Future<void> recoverUploads() async {
    final stateDir = model.client.paths.stateDirectory;
    if (stateDir.isEmpty) return;
    try {
      await _send({'cmd': 'recover_uploads', 'state_dir': stateDir});
    } catch (f) {
      debugPrint(tr('windows.remote.cleanupFailed', {'error': f}));
    }
  }

  Future<void> waitForInstallCleanup() async {}

  @override
  void dispose() {
    _disposed = true;
    unawaited(stop());
    super.dispose();
  }
}
