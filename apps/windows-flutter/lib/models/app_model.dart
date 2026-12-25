import '../i18n/app_i18n.dart';
import 'dart:async';

import 'package:flutter/foundation.dart';

import '../host/core_client.dart';
import '../host/core_task.dart';
import '../host/remote_server.dart';
import '../host/source_tasks.dart';
import 'cache_model.dart';
import 'library.dart';

class InstallationRefreshResult {
  const InstallationRefreshResult({this.recordsError, this.projectionError});
  final Object? recordsError, projectionError;
}

class AppModel extends ChangeNotifier {
  AppModel(this.client, {RemoteCommandTransport? remoteTransport}) : tasks = AppTasks(client) {
    cache = CacheModel(client, onGameCacheCleaned: () => unawaited(_refreshAfterCurrentScan()));
    remote = RemoteServer(this, transport: remoteTransport);
    tasks.addListener(_taskChanged);
  }

  final CoreClient client;
  final AppTasks tasks;
  late final CacheModel cache;
  late final RemoteServer remote;
  Future<void> _mutationTail = Future<void>.value();
  ScanSnapshot? snapshot;
  List<Map<String, dynamic>> sources = [], transactions = [];
  Map<String, dynamic>? _automaticUpdates;
  int? _automaticUpdatesRevision, settingsRevision;
  Object? error, sourceError, transactionError, stateRefreshError;
  bool scanning = false, _initialized = false, _ticking = false, _disposed = false;
  bool _installationDirty = false, _sourceSummaryPending = false;
  Timer? _scheduler;
  final _watched = <CoreTask>{};
  final _installRefreshes = Expando<Future<InstallationRefreshResult>>();
  Completer<void>? _scanFinished;
  final _pendingInstallations = <String>{}, _sourceRowsPending = <String>{};
  Future<InstallationRefreshResult>? _installationRead;
  int _readSequence = 0, _transactionReadSequence = 0, _sourceReadSequence = 0, _sourceAppliedSequence = 0, _sourceInvalidation = 0;
  final _rowReadSequence = <String, int>{}, _installationSequence = <String, int>{};

  void _notify() {
    if (!_disposed && !tasks.closing) notifyListeners();
  }

  int _rowIndex(String id) => snapshot?.rows.indexWhere((r) => r.id == id) ?? -1;

  bool _acceptRevision(int? rev) {
    if (rev == null) return true;
    if (settingsRevision != null && rev < settingsRevision!) return false;
    settingsRevision = rev;
    return true;
  }

  bool _olderSources(GameRow old, GameRow incoming) {
    final prev = old.discovery?['source_revisions'] as Map?, next = incoming.discovery?['source_revisions'] as Map?;
    if (prev == null || next == null) return false;
    return prev.entries.any((e) => next[e.key] is int && e.value is int && (next[e.key] as int) < (e.value as int));
  }

  GameRow _mergeProjection(GameRow? prev, GameRow incoming, int seq, {bool updateInstallation = true}) {
    final id = incoming.id;
    final stale = prev != null && ((_rowReadSequence[id] ?? 0) > seq || _olderSources(prev, incoming));
    final freshInstall = prev == null || (updateInstallation && (_installationSequence[id] ?? 0) <= seq);
    if (freshInstall) _installationSequence[id] = seq;
    var result = prev;
    if (!stale) {
      _rowReadSequence[id] = seq;
      result = prev == null ? incoming : _queryResult(prev, incoming);
    }
    final installed = freshInstall ? incoming.patchInstalled : prev.patchInstalled;
    return result!.patchInstalled == installed
        ? result
        : GameRow({...result.value, 'patch_installed': installed});
  }

  Future<void> _refreshAfterCurrentScan() async {
    await _scanFinished?.future;
    if (!_disposed && !tasks.closing) await refresh();
  }

  void _invalidateSources(Set<String> ids) {
    _sourceInvalidation++;
    _sourceSummaryPending = true;
    _sourceRowsPending.addAll(ids);
  }

  Future<void> _retrySourceReads({bool retrySummary = true}) async {
    if (retrySummary && _sourceSummaryPending) {
      try { await loadSources(); } catch (f) { sourceError = f; }
    }
    if (_sourceRowsPending.isNotEmpty) {
      final ids = Set<String>.of(_sourceRowsPending), gen = _sourceInvalidation;
      try {
        await project(ids, updateInstallation: false);
        if (gen == _sourceInvalidation) _sourceRowsPending.removeAll(ids);
      } catch (f) {
        stateRefreshError = f;
      }
    }
    _notify();
  }

  bool get sourceUpdating => tasks.sources.values.any((t) => t.method == 'update_source' && t.running);
  bool get sourceTaskRunning => tasks.sources.values.any((t) => t.running);

  bool queryRunning(GameRow row) => tasks.sources.values.any((t) => t.running && switch (t.method) {
    'match_games' => (t.arguments['instances'] as List? ?? []).isEmpty || (t.arguments['instances'] as List).contains(row.id),
    'rematch_game' => t.arguments['instance_id'] == row.id || t.arguments['appid'] == row.game['appid'],
    'update_source' => (row.value['sources'] as List? ?? []).any(
      (s) => s['id'] == t.arguments['source_id'] && s['enabled'] == true && s['subscribed'] != false,
    ),
    _ => false,
  });

  GameRow _queryResult(GameRow prev, GameRow incoming) {
    final status = incoming.discovery?['status'];
    if (status != 'failed' && status != 'incomplete') return incoming;
    final candidates = incoming.discovery?['candidates'] as List? ?? [];
    final oldCandidates = prev.discovery?['candidates'] as List? ?? [];
    final rowSources = incoming.value['sources'] as List?;
    bool active(Map<String, dynamic> e) =>
        rowSources == null || rowSources.any((s) => s['id'] == e['source_id'] && s['enabled'] == true && s['subscribed'] == true);
    final oldPatches = prev.patches.where((p) => p['source_id'] != null && active(p)).toList();
    final retained = oldCandidates.cast<Map<String, dynamic>>().where(active).toList();
    return GameRow({
      ...incoming.value,
      if (incoming.patches.isEmpty && oldPatches.isNotEmpty) 'patches': oldPatches,
      if (incoming.discovery != null)
        'discovery': {...incoming.discovery!, if (candidates.isEmpty && retained.isNotEmpty) 'candidates': retained},
    });
  }

  Future<void> initialize() async {
    if (_initialized) return;
    _initialized = true;
    await remote.recoverUploads();
    await refresh();
    _startScheduler();
  }

  void _taskChanged() {
    if (tasks.closing) {
      _scheduler?.cancel();
      _scheduler = null;
    } else if (_initialized && _scheduler == null) {
      _startScheduler();
    }
    final task = tasks.installation;
    if (task != null && _installRefreshes[task] == null) {
      _installRefreshes[task] = task.done.then((_) async =>
          !tasks.closing && !_disposed ? refreshInstallation({task.arguments['instance_id'] as String}) : const InstallationRefreshResult());
    }
    notifyListeners();
  }

  Future<InstallationRefreshResult> installationRefresh(CoreTask task) => _installRefreshes[task]!;

  Future<InstallationRefreshResult> refreshInstallation(Set<String> instanceIds) {
    _pendingInstallations.addAll(instanceIds);
    _installationDirty = true;
    return _installationRead ??= _drainInstallationReads();
  }

  Future<InstallationRefreshResult> _drainInstallationReads() async {
    Object? recordsError, projectionError;
    try {
      while (_installationDirty && !tasks.closing && !_disposed) {
        _installationDirty = false;
        final ids = Set<String>.of(_pendingInstallations);
        _pendingInstallations.clear();
        try {
          await loadTransactions();
          recordsError = null;
        } catch (f) {
          recordsError = transactionError = f;
        }
        try {
          if (ids.any((id) => _rowIndex(id) < 0)) {
            if (_scanFinished case final scan?) {
              await scan.future;
              if (error != null) throw error!;
            } else if (!tasks.closing && !_disposed && !await refresh()) {
              throw error ?? StateError(tr('windows.library.state_incomplete'));
            }
          }
          if (tasks.closing || _disposed) break;
          await project(ids.where((id) => _rowIndex(id) >= 0).toSet());
          projectionError = null;
        } catch (f) {
          projectionError = stateRefreshError = f;
        }
        _notify();
      }
      return InstallationRefreshResult(recordsError: recordsError, projectionError: projectionError);
    } finally {
      _installationRead = null;
    }
  }

  void _startScheduler() {
    if (tasks.closing || _scheduler != null) return;
    _scheduler = Timer.periodic(const Duration(seconds: 60), (_) => schedulerTick());
    schedulerTick(onOpen: true);
  }

  Future<void> schedulerTick({bool onOpen = false}) async {
    if (_ticking || tasks.closing) return;
    _ticking = true;
    try {
      try {
        await loadSources();
      } catch (f) {
        sourceError = f;
        _sourceSummaryPending = true;
      }
      await _retrySourceReads(retrySummary: false);
      if (tasks.closing || _disposed || _sourceSummaryPending || _automaticUpdatesRevision != settingsRevision) return;
      final updates = _automaticUpdates!;
      final eligible = <String, Map<String, dynamic>>{
        for (final i in (updates['periodic'] as List).cast<Map<String, dynamic>>()) i['source_id'] as String: i,
        if (onOpen) for (final i in (updates['on_open'] as List).cast<Map<String, dynamic>>()) i['source_id'] as String: i,
      };
      for (final s in sources) {
        final id = s['id'] as String, item = eligible[id];
        if (item != null && tasks.sources['update_source:$id']?.running != true) {
          startSource('update_source', {'source_id': id, 'force': item['force'] as bool});
        }
      }
    } catch (f) {
      sourceError = f;
      _notify();
    } finally {
      _ticking = false;
    }
  }

  Future<bool> refresh() async {
    if (scanning || tasks.closing) return false;
    scanning = true;
    final finished = _scanFinished = Completer<void>();
    error = null;
    notifyListeners();
    try {
      final seq = ++_readSequence;
      final value = await client.call('scan') as Map<String, dynamic>;
      if (tasks.closing || _disposed) return false;
      final rev = value['settings_revision'] as int?;
      if (!_acceptRevision(rev)) throw StateError(tr('windows.library.sources_changed_library'));
      final prev = {for (final r in snapshot?.rows ?? <GameRow>[]) r.id: r};
      final next = ScanSnapshot(value);
      for (var i = 0; i < next.rows.length; i++) {
        next.rows[i] = _mergeProjection(prev[next.rows[i].id], next.rows[i], seq);
      }
      snapshot = next;
      stateRefreshError = null;
      notifyListeners();
      try { await loadTransactions(); } catch (f) { transactionError = f; }
      try { await loadSources(); } catch (f) { sourceError = f; }
      if (tasks.closing || _disposed) return false;
      final pending = next.pendingMatchInstances;
      if ((rev == settingsRevision || rev == null) && pending.isNotEmpty && tasks.sources['match_games:match']?.running != true) {
        startSource('match_games', {'instances': pending});
      }
      return true;
    } catch (f) {
      error = f;
      return false;
    } finally {
      scanning = false;
      _scanFinished = null;
      finished.complete();
      _notify();
    }
  }

  Future<void> loadTransactions() async {
    final seq = ++_transactionReadSequence;
    final value = (await client.call('list_transactions') as List).cast<Map<String, dynamic>>();
    if (_disposed || tasks.closing || seq != _transactionReadSequence) return;
    transactions = value;
    transactionError = null;
    notifyListeners();
  }

  Future<void> loadSources() async {
    final seq = ++_sourceReadSequence, gen = _sourceInvalidation;
    final value = await client.call('list_sources') as Map<String, dynamic>;
    if (_disposed || tasks.closing) return;
    if (!_acceptRevision(value['settings_revision'] as int?) || seq < _sourceAppliedSequence) {
      throw StateError(tr('windows.library.sources_changed'));
    }
    _sourceAppliedSequence = seq;
    sources = (value['sources'] as List).cast<Map<String, dynamic>>();
    _automaticUpdates = value['automatic_updates'] as Map<String, dynamic>;
    _automaticUpdatesRevision = value['settings_revision'] as int;
    if (gen == _sourceInvalidation) _sourceSummaryPending = false;
    sourceError = null;
    notifyListeners();
  }

  Future<List<Map<String, dynamic>>> gameSources(String instanceId) async =>
      (await client.call('list_game_sources', {'instance_id': instanceId}) as List).cast<Map<String, dynamic>>();

  Future<Map<String, dynamic>> mutate(String method, Map<String, Object?> args) {
    final op = _mutationTail.then((_) => _mutate(method, args));
    _mutationTail = op.then<void>((_) {}, onError: (Object _) {});
    return op;
  }

  Future<Map<String, dynamic>> _mutate(String method, Map<String, Object?> args) async {
    if (tasks.closing) throw const CoreError('app_closing');
    if (method == 'remove_source' && tasks.sources['update_source:${args['source_id']}']?.running == true) {
      throw const CoreError('source_task_busy');
    }
    final value = await client.call(method, args) as Map<String, dynamic>;
    _acceptRevision(value['settings_revision'] as int);
    if (scanning) unawaited(_refreshAfterCurrentScan());
    final sourceId = args['source_id'] as String?;
    final ids = args['instance_id'] is String ? {args['instance_id'] as String} : snapshot?.rows.map((r) => r.id).toSet() ?? <String>{};
    _invalidateSources(ids);
    if (sourceId != null || method == 'import_script_source') {
      final replacesAll = method == 'import_script_source';
      bool retained(dynamic id) => id == null || (!replacesAll && id != sourceId);
      sources = sources.where((s) => retained(s['id'])).toList();
      for (final id in ids) {
        final i = _rowIndex(id);
        if (i < 0) continue;
        final row = snapshot!.rows[i];
        snapshot!.rows[i] = GameRow({
          ...row.value,
          'patches': row.patches.where((p) => retained(p['source_id'])).toList(),
          if (row.discovery != null)
            'discovery': {
              ...row.discovery!,
              'status': 'pending',
              'candidates': (row.discovery!['candidates'] as List? ?? []).where((c) => retained(c['source_id'])).toList(),
            },
        });
      }
    }
    notifyListeners();
    await _retrySourceReads();
    if (_sourceSummaryPending || _sourceRowsPending.isNotEmpty) {
      stateRefreshError = CoreError('state_refresh_failed', tr('windows.library.saved_refresh_failed', {'revision': settingsRevision, 'error': stateRefreshError ?? sourceError}));
      notifyListeners();
    }
    final rule = value['rule'];
    if (method == 'import_script_source' && args['source_id'] == null && rule is Map<String, dynamic> && rule['role'] == 'publisher' && rule['enabled'] == true && !tasks.closing) {
      try {
        startSource('update_source', {'source_id': rule['id'] as String, 'force': true});
      } on CoreError catch (f) {
        return {...value, 'task_error': {'code': f.code, 'detail': f.detail}};
      }
    }
    return value;
  }

  Future<void> project(Set<String> instanceIds, {bool updateInstallation = true}) async {
    if (instanceIds.isEmpty) return;
    final seq = ++_readSequence;
    final value = await client.call('project_instances', {'instance_ids': instanceIds.toList()}) as Map<String, dynamic>;
    if (_disposed || tasks.closing) return;
    if (!_acceptRevision(value['settings_revision'] as int?)) throw StateError(tr('windows.library.sources_changed_state'));
    var stale = false;
    for (final raw in value['instances'] as List) {
      final row = GameRow(raw as Map<String, dynamic>), i = _rowIndex(row.id);
      if (i >= 0) {
        final prev = snapshot!.rows[i];
        stale |= _olderSources(prev, row);
        snapshot!.rows[i] = _mergeProjection(prev, row, seq, updateInstallation: updateInstallation);
      }
    }
    if (stale) {
      notifyListeners();
      throw StateError(tr('windows.library.index_changed'));
    }
    stateRefreshError = null;
    notifyListeners();
  }

  CoreTask startSource(String method, Map<String, Object?> arguments) {
    final task = tasks.startSource(method, arguments);
    if (!_watched.add(task)) return task;
    final touched = <String>{
      if (method == 'match_games') ...((arguments['instances'] as List?) ?? []).cast<String>(),
      if (method == 'rematch_game' && arguments['instance_id'] is String) arguments['instance_id'] as String,
      for (final r in snapshot?.rows ?? <GameRow>[])
        if ((method == 'rematch_game' && r.game['appid'] == arguments['appid']) ||
            (method == 'update_source' && (r.value['sources'] as List? ?? []).any((s) => s['id'] == arguments['source_id'])))
          r.id,
    };
    task.events.listen((event) {
      if (_disposed || tasks.closing || !_acceptRevision(event['settings_revision'] as int?)) return;
      final seq = ++_readSequence;
      if (event['event'] == 'match_update') {
        final rows = snapshot?.rows ?? const <GameRow>[];
        for (final (index, r) in rows.indexed) {
          if (r.id != event['instance_id'] && r.game['appid'] != event['appid']) continue;
          touched.add(r.id);
          final incoming = GameRow({
            ...r.value,
            'discovery': {
              'status': event['status'], 'candidates': event['candidates'],
              'diagnostics': event['diagnostics'], 'source_revisions': event['source_revisions'],
            },
          });
          rows[index] = _mergeProjection(r, incoming, seq, updateInstallation: false);
        }
      }
      notifyListeners();
    });
    task.done.then((_) async {
      if (_disposed || tasks.closing) return;
      try {
        if (task.error != null) debugPrint(tr('windows.library.source_query', {'error': task.error}));
        if (task.diagnostics.isNotEmpty) debugPrint(task.diagnostics);
        if (task.result case final Map res) {
          _acceptRevision(res['settings_revision'] as int?);
          final appids = method == 'update_source' ? res['affected_appids'] as List : (res['results'] as List).map((m) => m['appid']).toList();
          touched.addAll((snapshot?.rows ?? <GameRow>[]).where((r) => appids.contains(r.game['appid'])).map((r) => r.id));
        }
        _invalidateSources(touched);
        await _retrySourceReads();
      } catch (f) {
        debugPrint(tr('windows.library.source_refresh_failed', {'error': f}));
      } finally {
        _watched.remove(task);
        _notify();
      }
    });
    return task;
  }

  void rematch(GameRow row) => startSource('rematch_game', {'instance_id': row.id});

  @override
  void dispose() {
    _disposed = true;
    _scheduler?.cancel();
    tasks.removeListener(_taskChanged);
    tasks.dispose();
    cache.dispose();
    remote.dispose();
    super.dispose();
  }
}
