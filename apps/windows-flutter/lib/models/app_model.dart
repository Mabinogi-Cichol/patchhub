import 'dart:async';

import 'package:flutter/foundation.dart';

import '../host/core_client.dart';
import '../host/core_task.dart';
import '../host/remote_server.dart';
import '../host/source_tasks.dart';
import 'library.dart';
import 'cache_model.dart';

class InstallationRefreshResult {
  const InstallationRefreshResult({this.recordsError, this.projectionError});
  final Object? recordsError;
  final Object? projectionError;
}

class AppModel extends ChangeNotifier {
  AppModel(this.client) : tasks = AppTasks(client) {
    cache = CacheModel(
      client,
      onGameCacheCleaned: () => unawaited(_refreshAfterCurrentScan()),
    );
    remote = RemoteServer(this);
    tasks.addListener(_taskChanged);
  }
  final CoreClient client;
  final AppTasks tasks;
  late final CacheModel cache;
  late final RemoteServer remote;
  Future<void> _mutationTail = Future<void>.value();
  ScanSnapshot? snapshot;
  List<Map<String, dynamic>> sources = [];
  Map<String, dynamic>? _automaticUpdates;
  int? _automaticUpdatesRevision;
  List<Map<String, dynamic>> transactions = [];
  Object? error;
  Object? sourceError;
  Object? transactionError;
  Object? stateRefreshError;
  int? settingsRevision;
  bool scanning = false;
  bool _initialized = false;
  bool _ticking = false;
  Timer? _scheduler;
  final _watched = <CoreTask>{};
  final _installRefreshes = Expando<Future<InstallationRefreshResult>>();
  Completer<void>? _scanFinished;
  final _pendingInstallations = <String>{};
  Future<InstallationRefreshResult>? _installationRead;
  bool _installationDirty = false;
  int _readSequence = 0;
  final _rowReadSequence = <String, int>{};
  final _localArchiveSequence = <String, int>{};
  int _transactionReadSequence = 0;
  bool _disposed = false;
  int _sourceReadSequence = 0;
  int _sourceAppliedSequence = 0;
  int _sourceInvalidation = 0;
  bool _sourceSummaryPending = false;
  final _sourceRowsPending = <String>{};

  bool _acceptRevision(int? revision) {
    if (revision == null) return true;
    if (settingsRevision != null && revision < settingsRevision!) return false;
    settingsRevision = revision;
    return true;
  }

  bool _olderSources(GameRow old, GameRow incoming) {
    final previous = old.discovery?['source_revisions'] as Map?;
    final next = incoming.discovery?['source_revisions'] as Map?;
    if (previous == null || next == null) return false;
    return previous.entries.any(
      (entry) =>
          next[entry.key] is int &&
          entry.value is int &&
          (next[entry.key] as int) < (entry.value as int),
    );
  }

  GameRow _mergeProjection(GameRow? previous, GameRow incoming, int sequence) {
    final id = incoming.id;
    final sourceStale =
        previous != null &&
        ((_rowReadSequence[id] ?? 0) > sequence ||
            _olderSources(previous, incoming));
    final freshArchive = (_localArchiveSequence[id] ?? 0) <= sequence;
    if (freshArchive) _localArchiveSequence[id] = sequence;
    final GameRow result;
    if (sourceStale) {
      result = previous;
    } else {
      _rowReadSequence[id] = sequence;
      result = previous == null ? incoming : _queryResult(previous, incoming);
    }
    final archive = freshArchive
        ? incoming.localArchive
        : previous?.localArchive;
    if (result.localArchive == archive) return result;
    return GameRow({
      ...result.value,
      'installation': {...?result.installation, 'local_archive': archive},
    });
  }

  Future<void> _refreshAfterCurrentScan() async {
    final scan = _scanFinished;
    if (scan != null) await scan.future;
    if (!_disposed && !tasks.closing) await refresh();
  }

  void _invalidateSources(Set<String> ids) {
    _sourceInvalidation++;
    _sourceSummaryPending = true;
    _sourceRowsPending.addAll(ids);
  }

  Future<void> _retrySourceReads({bool retrySummary = true}) async {
    if (retrySummary && _sourceSummaryPending) {
      try {
        await loadSources();
      } catch (failure) {
        sourceError = failure;
      }
    }
    if (_sourceRowsPending.isNotEmpty) {
      final ids = Set<String>.of(_sourceRowsPending);
      final generation = _sourceInvalidation;
      try {
        await project(ids);
        if (generation == _sourceInvalidation) {
          _sourceRowsPending.removeAll(ids);
        }
      } catch (failure) {
        stateRefreshError = failure;
      }
    }
    if (!_disposed && !tasks.closing) notifyListeners();
  }

  bool get sourceUpdating => tasks.sources.values.any(
    (task) => task.method == 'update_source' && task.running,
  );

  bool get sourceTaskRunning =>
      tasks.sources.values.any((task) => task.running);

  bool queryRunning(GameRow row) => tasks.sources.values.any((task) {
    if (!task.running) return false;
    return switch (task.method) {
      'match_games' =>
        (task.arguments['instances'] as List? ?? []).isEmpty ||
            (task.arguments['instances'] as List).contains(row.id),
      'rematch_game' =>
        task.arguments['instance_id'] == row.id ||
            task.arguments['appid'] == row.game['appid'],
      'update_source' => (row.value['sources'] as List? ?? []).any(
        (source) =>
            source['id'] == task.arguments['source_id'] &&
            source['enabled'] == true &&
            source['subscribed'] != false,
      ),
      _ => false,
    };
  });

  GameRow _queryResult(GameRow previous, GameRow incoming) {
    final status = incoming.discovery?['status'];
    if (status != 'failed' && status != 'incomplete') return incoming;
    final candidates = incoming.discovery?['candidates'] as List? ?? [];
    final oldCandidates = previous.discovery?['candidates'] as List? ?? [];
    final sources = incoming.value['sources'] as List?;
    bool sourceActive(Map<String, dynamic> entry) =>
        sources == null ||
        sources.any(
          (source) =>
              source['id'] == entry['source_id'] &&
              source['enabled'] == true &&
              source['subscribed'] == true,
        );
    final oldPatches = previous.patches
        .where((patch) => patch['source_id'] != null && sourceActive(patch))
        .map(
          (patch) => {
            ...patch,
            'detection': {
              ...patch['detection'] as Map<String, dynamic>,
              'status': 'unknown',
            },
          },
        )
        .toList();
    final retainedCandidates = oldCandidates
        .cast<Map<String, dynamic>>()
        .where(sourceActive)
        .toList();
    return GameRow({
      ...incoming.value,
      if (incoming.patches.isEmpty && oldPatches.isNotEmpty)
        'patches': oldPatches,
      if (incoming.discovery != null)
        'discovery': {
          ...incoming.discovery!,
          if (candidates.isEmpty && retainedCandidates.isNotEmpty)
            'candidates': retainedCandidates,
        },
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
      _installRefreshes[task] = task.done.then((_) async {
        if (!tasks.closing && !_disposed) {
          return refreshInstallation({task.arguments['instance_id'] as String});
        }
        return const InstallationRefreshResult();
      });
    }
    notifyListeners();
  }

  Future<InstallationRefreshResult> installationRefresh(CoreTask task) =>
      _installRefreshes[task]!;

  Future<InstallationRefreshResult> refreshInstallation(
    Set<String> instanceIds,
  ) {
    _pendingInstallations.addAll(instanceIds);
    _installationDirty = true;
    return _installationRead ??= _drainInstallationReads();
  }

  Future<InstallationRefreshResult> _drainInstallationReads() async {
    Object? recordsError;
    Object? projectionError;
    try {
      while (_installationDirty && !tasks.closing && !_disposed) {
        _installationDirty = false;
        final ids = Set<String>.of(_pendingInstallations);
        _pendingInstallations.clear();
        try {
          await loadTransactions();
          recordsError = null;
        } catch (failure) {
          recordsError = failure;
          transactionError = failure;
        }
        try {
          if (ids.any(
            (id) => !(snapshot?.rows.any((row) => row.id == id) ?? false),
          )) {
            final scan = _scanFinished;
            if (scan != null) {
              await scan.future;
              if (error != null) throw error!;
            } else if (!tasks.closing && !_disposed) {
              if (!await refresh()) throw error ?? StateError('状态读取未完成');
            }
          }
          if (tasks.closing || _disposed) break;
          final present = ids
              .where((id) => snapshot?.rows.any((row) => row.id == id) == true)
              .toSet();
          await project(present);
          projectionError = null;
        } catch (failure) {
          projectionError = failure;
          stateRefreshError = failure;
        }
        if (!_disposed && !tasks.closing) notifyListeners();
      }
      return InstallationRefreshResult(
        recordsError: recordsError,
        projectionError: projectionError,
      );
    } finally {
      _installationRead = null;
    }
  }

  void _startScheduler() {
    if (tasks.closing || _scheduler != null) return;
    _scheduler = Timer.periodic(
      const Duration(seconds: 60),
      (_) => schedulerTick(),
    );
    schedulerTick(onOpen: true);
  }

  Future<void> schedulerTick({bool onOpen = false}) async {
    if (_ticking || tasks.closing) return;
    _ticking = true;
    try {
      try {
        await loadSources();
      } catch (failure) {
        sourceError = failure;
        _sourceSummaryPending = true;
      }
      await _retrySourceReads(retrySummary: false);
      if (tasks.closing ||
          _disposed ||
          _sourceSummaryPending ||
          _automaticUpdatesRevision != settingsRevision) {
        return;
      }
      final updates = _automaticUpdates!;
      final periodic = (updates['periodic'] as List)
          .cast<Map<String, dynamic>>();
      final opening = onOpen
          ? (updates['on_open'] as List).cast<Map<String, dynamic>>()
          : <Map<String, dynamic>>[];
      final eligible = <String, Map<String, dynamic>>{
        for (final item in periodic) item['source_id'] as String: item,
        for (final item in opening) item['source_id'] as String: item,
      };
      for (final source in sources) {
        final id = source['id'] as String;
        final item = eligible[id];
        if (item == null ||
            tasks.sources['update_source:$id']?.running == true) {
          continue;
        }
        startSource('update_source', {
          'source_id': id,
          'force': item['force'] as bool,
        });
      }
    } catch (failure) {
      sourceError = failure;
      if (!_disposed && !tasks.closing) notifyListeners();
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
      final sequence = ++_readSequence;
      final value = await client.call('scan') as Map<String, dynamic>;
      if (tasks.closing || _disposed) return false;
      final revision = value['settings_revision'] as int?;
      if (!_acceptRevision(revision)) {
        throw StateError('来源设置已更新，请重新读取游戏列表');
      }
      final previous = {
        for (final row in snapshot?.rows ?? <GameRow>[]) row.id: row,
      };
      final next = ScanSnapshot(value);
      for (var index = 0; index < next.rows.length; index++) {
        final row = next.rows[index];
        next.rows[index] = _mergeProjection(previous[row.id], row, sequence);
      }
      snapshot = next;
      stateRefreshError = null;
      notifyListeners();
      // The journal read follows scan; do not parallelize these operations.
      try {
        await loadTransactions();
      } catch (failure) {
        transactionError = failure;
      }
      try {
        await loadSources();
      } catch (failure) {
        sourceError = failure;
      }
      if (tasks.closing || _disposed) return false;
      final pending = next.pendingMatchInstances;
      if ((revision == settingsRevision || revision == null) &&
          pending.isNotEmpty &&
          tasks.sources['match_games:match']?.running != true) {
        startSource('match_games', {'instances': pending});
      }
      return true;
    } catch (failure) {
      error = failure;
      return false;
    } finally {
      scanning = false;
      _scanFinished = null;
      finished.complete();
      if (!_disposed && !tasks.closing) notifyListeners();
    }
  }

  Future<void> loadTransactions() async {
    final sequence = ++_transactionReadSequence;
    final value = (await client.call('list_transactions') as List)
        .cast<Map<String, dynamic>>();
    if (_disposed || tasks.closing || sequence != _transactionReadSequence) {
      return;
    }
    transactions = value;
    transactionError = null;
    notifyListeners();
  }

  Future<void> loadSources() async {
    final sequence = ++_sourceReadSequence;
    final generation = _sourceInvalidation;
    final value = await client.call('list_sources') as Map<String, dynamic>;
    if (_disposed || tasks.closing) return;
    if (!_acceptRevision(value['settings_revision'] as int?) ||
        sequence < _sourceAppliedSequence) {
      throw StateError('来源设置已更新，请重新读取来源');
    }
    _sourceAppliedSequence = sequence;
    sources = (value['sources'] as List).cast<Map<String, dynamic>>();
    _automaticUpdates = value['automatic_updates'] as Map<String, dynamic>;
    _automaticUpdatesRevision = value['settings_revision'] as int;
    if (generation == _sourceInvalidation) _sourceSummaryPending = false;
    sourceError = null;
    notifyListeners();
  }

  Future<List<Map<String, dynamic>>> gameSources(String instanceId) async =>
      (await client.call('list_game_sources', {
        'instance_id': instanceId,
      }) as List).cast<Map<String, dynamic>>();

  Future<Map<String, dynamic>> mutate(
    String method,
    Map<String, Object?> args,
  ) {
    final operation = _mutationTail.then((_) => _mutate(method, args));
    // Keep subsequent writes runnable; the caller still receives this error.
    _mutationTail = operation.then<void>((_) {}, onError: (Object _) {});
    return operation;
  }

  Future<Map<String, dynamic>> _mutate(
    String method,
    Map<String, Object?> args,
  ) async {
    if (tasks.closing) throw const CoreError('app_closing');
    if (method == 'remove_source' &&
        tasks.sources['update_source:${args['source_id']}']?.running == true) {
      throw const CoreError('source_task_busy');
    }
    final value = await client.call(method, args) as Map<String, dynamic>;
    _acceptRevision(value['settings_revision'] as int);
    if (scanning) unawaited(_refreshAfterCurrentScan());
    final sourceId = args['source_id'] as String?;
    final ids = args['instance_id'] is String
        ? {args['instance_id'] as String}
        : snapshot?.rows.map((row) => row.id).toSet() ?? <String>{};
    _invalidateSources(ids);
    if (sourceId != null || method == 'import_script_source') {
      final replacesAll = method == 'import_script_source';
      bool retained(dynamic id) =>
          id == null || (!replacesAll && id != sourceId);
      sources = sources.where((source) => retained(source['id'])).toList();
      for (final id in ids) {
        final index = snapshot?.rows.indexWhere((row) => row.id == id) ?? -1;
        if (index < 0) continue;
        final row = snapshot!.rows[index];
        snapshot!.rows[index] = GameRow({
          ...row.value,
          if (row.installation != null)
            'installation': {
              ...row.installation!,
              'source_patch_verified': row.patches.any(
                (patch) =>
                    retained(patch['source_id']) &&
                    [
                      'installed_managed',
                      'installed_external',
                    ].contains(patch['detection']['status']),
              ),
            },
          'patches': row.patches
              .where((patch) => retained(patch['source_id']))
              .toList(),
          if (row.discovery != null)
            'discovery': {
              ...row.discovery!,
              'status': 'pending',
              'candidates': (row.discovery!['candidates'] as List? ?? [])
                  .where((candidate) => retained(candidate['source_id']))
                  .toList(),
            },
        });
      }
    }
    notifyListeners();
    await _retrySourceReads();
    if (_sourceSummaryPending || _sourceRowsPending.isNotEmpty) {
      stateRefreshError = CoreError(
        'state_refresh_failed',
        '设置已保存（版本 $settingsRevision），状态刷新失败：${stateRefreshError ?? sourceError}',
      );
      notifyListeners();
    }
    final isInitialImport =
        method == 'import_script_source' && args['source_id'] == null;
    final rule = value['rule'];
    if (isInitialImport &&
        rule is Map<String, dynamic> &&
        rule['role'] == 'publisher' &&
        rule['enabled'] == true &&
        !tasks.closing) {
      try {
        startSource('update_source', {
          'source_id': rule['id'] as String,
          'force': true,
        });
      } on CoreError catch (failure) {
        return {
          ...value,
          'task_error': {'code': failure.code, 'detail': failure.detail},
        };
      }
    }
    return value;
  }

  Future<void> project(Set<String> instanceIds) async {
    if (instanceIds.isEmpty) return;
    final sequence = ++_readSequence;
    final value = await client.call('project_instances', {
      'instance_ids': instanceIds.toList(),
    }) as Map<String, dynamic>;
    if (_disposed || tasks.closing) return;
    if (!_acceptRevision(value['settings_revision'] as int?)) {
      throw StateError('来源设置已更新，请重新读取游戏状态');
    }
    final rows = (value['instances'] as List).map(
      (row) => GameRow(row as Map<String, dynamic>),
    );
    var staleSources = false;
    for (final row in rows) {
      final index =
          snapshot?.rows.indexWhere((item) => item.id == row.id) ?? -1;
      if (index >= 0) {
        final previous = snapshot!.rows[index];
        staleSources |= _olderSources(previous, row);
        snapshot!.rows[index] = _mergeProjection(previous, row, sequence);
      }
    }
    if (staleSources) {
      notifyListeners();
      throw StateError('来源索引已更新，请重新读取游戏状态');
    }
    stateRefreshError = null;
    notifyListeners();
  }

  CoreTask startSource(String method, Map<String, Object?> arguments) {
    final task = tasks.startSource(method, arguments);
    if (!_watched.add(task)) return task;
    final touched = <String>{
      if (method == 'match_games')
        ...((arguments['instances'] as List?) ?? []).cast<String>(),
      if (method == 'rematch_game' && arguments['instance_id'] is String)
        arguments['instance_id'] as String,
      for (final row in snapshot?.rows ?? <GameRow>[])
        if ((method == 'rematch_game' &&
                row.game['appid'] == arguments['appid']) ||
            (method == 'update_source' &&
                (row.value['sources'] as List? ?? []).any(
                  (source) => source['id'] == arguments['source_id'],
                )))
          row.id,
    };
    task.events.listen((event) {
      if (_disposed || tasks.closing) return;
      if (!_acceptRevision(event['settings_revision'] as int?)) return;
      final sequence = ++_readSequence;
      if (event['event'] == 'match_update') {
        for (final row in snapshot?.rows ?? <GameRow>[]) {
          if (row.id == event['instance_id'] ||
              row.game['appid'] == event['appid']) {
            touched.add(row.id);
            final index = snapshot!.rows.indexOf(row);
            final incoming = GameRow({
              ...row.value,
              'discovery': {
                'status': event['status'],
                'candidates': event['candidates'],
                'diagnostics': event['diagnostics'],
                'source_revisions': event['source_revisions'],
              },
            });
            if (_olderSources(row, incoming)) continue;
            _rowReadSequence[row.id] = sequence;
            snapshot!.rows[index] = _queryResult(row, incoming);
          }
        }
      }
      notifyListeners();
    });
    task.done.then((_) async {
      if (_disposed || tasks.closing) return;
      try {
        if (task.error != null) debugPrint('来源查询：${task.error}');
        if (task.diagnostics.isNotEmpty) debugPrint(task.diagnostics);
        if (task.result case final Map result) {
          _acceptRevision(result['settings_revision'] as int?);
          final appids = method == 'update_source'
              ? result['affected_appids'] as List
              : (result['results'] as List)
                    .map((match) => match['appid'])
                    .toList();
          touched.addAll(
            (snapshot?.rows ?? <GameRow>[])
                .where((row) => appids.contains(row.game['appid']))
                .map((row) => row.id),
          );
        }
        _invalidateSources(touched);
        await _retrySourceReads();
      } catch (failure) {
        debugPrint('来源任务结束后的状态刷新失败：$failure');
      } finally {
        _watched.remove(task);
        if (!_disposed && !tasks.closing) notifyListeners();
      }
    });
    return task;
  }

  void rematch(GameRow row) =>
      startSource('rematch_game', {'instance_id': row.id});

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
