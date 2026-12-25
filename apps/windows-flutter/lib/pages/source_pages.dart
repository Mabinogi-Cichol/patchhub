import 'package:flutter/material.dart';

import '../host/core_task.dart';
import '../host/desktop_services.dart';
import '../i18n/app_i18n.dart';
import '../models/app_model.dart';
import '../models/library.dart';
import '../presentation/library_presentation.dart';
import 'common_ui.dart';
import 'script_source_editor.dart';

String sourceTime(dynamic seconds) => seconds == null
    ? tr('windows.sourcePages.noRecord')
    : DateTime.fromMillisecondsSinceEpoch((seconds as int) * 1000).toLocal().toString().split('.').first;

class TaskSummary extends StatelessWidget {
  const TaskSummary({super.key, required this.task});
  final CoreTask task;

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final query = const {'match_games', 'rematch_game'}.contains(task.method);
    if (query && !task.running) return const SizedBox.shrink();
    final progress = task.progress, total = progress?['total'] as int?, completed = progress?['completed'] as int?;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (task.running) ...[
          LinearProgressIndicator(value: total != null && total > 0 ? (completed! / total).clamp(0, 1) : null),
          Text(task.cancelRequested ? tr('windows.sourcePages.cancellingWait') : '${progress?['phase'] ?? tr('windows.sourcePages.starting')}${total != null && total > 0 ? ' · $completed / $total' : ''}'),
          TextButton(onPressed: task.cancelRequested ? null : task.cancel, child: Text(tr('windows.sourcePages.cancelTask'))),
        ] else if (task.error != null)
          SelectableText(tr('windows.sourcePages.taskResult', {'status': statusLabel(task.error!.code), 'detail': task.error!.detail == null ? '' : '\n${task.error!.detail}'}))
        else
          Text(tr('windows.sourcePages.taskCompleted')),
        if (!query && task.controlError != null) SelectableText(tr('windows.sourcePages.cancelError', {'error': task.controlError})),
        if (!query && task.diagnostics.isNotEmpty) ExpansionTile(title: Text(tr('windows.sourcePages.diagnostics')), children: [SelectableText(task.diagnostics)]),
      ],
    );
  }
}

class GlobalSourcesPage extends StatefulWidget {
  const GlobalSourcesPage({super.key, required this.model});
  final AppModel model;
  @override
  State<GlobalSourcesPage> createState() => _GlobalSourcesPageState();
}

class _GlobalSourcesPageState extends State<GlobalSourcesPage> {
  final expanded = <String>{};
  final intervals = <String, String>{}, names = <String, String>{};
  final errors = <String, Object>{};
  bool saving = false;

  Future<T?> _withSaving<T>(String key, Future<T> Function() action) async {
    setState(() {
      saving = true;
      errors.remove(key);
    });
    try {
      return await action();
    } catch (f) {
      if (mounted) setState(() => errors[key] = f);
      return null;
    } finally {
      if (mounted) setState(() => saving = false);
    }
  }

  Future<void> save(String key, String method, Map<String, Object?> args) =>
      _withSaving(key, () => widget.model.mutate(method, args));

  Future<void> removeSource(String sourceId, String name) async {
    if (!await confirmDialog(
      context,
      title: tr('windows.sourcePages.deleteNamed', {'name': name}),
      content: Text(tr('windows.sourcePages.deleteNotice')),
      confirmLabel: tr('windows.sourcePages.delete'),
    )) {
      return;
    }
    await save(sourceId, 'remove_source', {'source_id': sourceId});
  }

  Future<void> editScript([String? sourceId, bool readOnly = false]) async {
    final document = sourceId == null ? null : await _withSaving(
      sourceId,
      () async => await widget.model.client.call('get_script_source', {'source_id': sourceId}) as Map<String, dynamic>,
    );
    if (!mounted || (sourceId != null && document == null)) return;
    Map<String, dynamic>? savedResult;
    final saved = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (_) => ScriptSourceEditor(
        document: document,
        readOnly: readOnly,
        onLoadPrompt: readOnly || sourceId != null
            ? null
            : () async => (await widget.model.client.call('get_script_source_prompt') as Map<String, dynamic>)['prompt'] as String,
        onSave: (params) async => savedResult = await widget.model.mutate('import_script_source', params),
      ),
    );
    if (saved == true && mounted) {
      setState(() {});
      final rule = savedResult?['rule'];
      final started = sourceId == null && savedResult?['task_error'] == null && rule is Map<String, dynamic> && rule['role'] == 'publisher' && rule['enabled'] == true;
      showSnack(
        context,
        savedResult?['task_error'] != null
            ? tr('windows.sourcePages.firstUpdateFailed', {'error': savedResult!['task_error']})
            : started ? tr('windows.sourcePages.firstUpdateStarted') : tr('windows.sourcePages.scriptSaved'),
      );
    }
  }

  Future<void> open(String url) async {
    try {
      await DesktopServices().openSource(Uri.parse(url));
    } catch (f) {
      if (mounted) showSnack(context, '$f');
    }
  }

  bool _isFallback(Map<String, dynamic> s) => s['role'] == 'fallback_indexer' || s['id'] == 'hgamer';

  void _updateSource(String id) {
    widget.model.startSource('update_source', {
      'source_id': id,
      'force': false,
    });
  }

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    return ListView(
    key: const PageStorageKey('global-sources'),
    padding: const EdgeInsets.all(24),
    children: [
      Text(tr('windows.settings.sources'), style: Theme.of(context).textTheme.headlineSmall),
      Text(tr('windows.sourcePages.description')),
      if (widget.model.sourceError != null) SelectableText(tr('windows.sourcePages.loadFailed', {'error': widget.model.sourceError})),
      if (widget.model.stateRefreshError != null) SelectableText('${widget.model.stateRefreshError}'),
      const SizedBox(height: 12),
      leftAligned(OutlinedButton.icon(
        onPressed: saving || widget.model.tasks.closing ? null : () => editScript(),
        icon: const Icon(Icons.code),
        label: Text(tr('windows.sourceEditor.importScript')),
      )),
      leftAligned(TextButton.icon(
        onPressed: widget.model.tasks.closing ? null : () => widget.model.startSource('match_games', {}),
        icon: const Icon(Icons.manage_search),
        label: Text(tr('windows.sourcePages.rematchLibrary')),
      )),
      for (final task in widget.model.tasks.sources.values.where((t) => t.method != 'update_source' && t.running))
        paddedCard(padding: const EdgeInsets.all(12), child: TaskSummary(task: task)),
      for (final fallback in [false, true]) ...[
        const SizedBox(height: 16),
        if (fallback) ...[
          Text(tr('windows.sourceEditor.fallback'), style: Theme.of(context).textTheme.titleMedium),
          Text(tr('windows.sourcePages.fallbackDescription')),
        ] else
          _publisherHeader(context),
        const SizedBox(height: 12),
        for (final s in widget.model.sources.where((s) => _isFallback(s) == fallback)) sourceCard(s, fallback),
      ],
    ],
    );
  }

  Widget _publisherHeader(BuildContext context) {
    final pendingIds = [
      for (final s in widget.model.sources)
        if (!_isFallback(s) && s['enabled'] == true && widget.model.tasks.sources['update_source:${s['id']}']?.running != true)
          s['id'] as String,
    ];
    return Row(children: [
      Expanded(child: Text(tr('windows.sourceEditor.index'), style: Theme.of(context).textTheme.titleMedium)),
      refreshActionButton(
        key: const PageStorageKey('sources:update-all'),
        onPressed: saving || widget.model.tasks.closing || pendingIds.isEmpty
            ? null
            : () {
                for (final id in pendingIds) {
                  _updateSource(id);
                }
              },
        label: tr('windows.sourcePages.updateAll'),
      ),
    ]);
  }

  Widget sourceCard(Map<String, dynamic> source, bool fallback) {
    final id = source['id'] as String, task = widget.model.tasks.sources['update_source:$id'], running = task?.running == true;
    String hosts(String k) => ((source[k] as List?) ?? const []).isEmpty ? tr('windows.sourceEditor.none') : (source[k] as List).join(' · ');
    return Card(
      child: borderlessExpansionTile(
        tilePadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
        key: PageStorageKey('source:$id'),
        initiallyExpanded: expanded.contains(id),
        maintainState: true,
        onExpansionChanged: (v) => setState(() => v ? expanded.add(id) : expanded.remove(id)),
        title: Text(source['name'] as String),
        trailing: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (!fallback) ...[
              IconButton(
                key: PageStorageKey('source:$id:quick-refresh'),
                tooltip: tr('windows.sourcePages.updateIndex'),
                onPressed: running || saving || widget.model.tasks.closing
                    ? null
                    : () => _updateSource(id),
                icon: running ? const SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2)) : const Icon(Icons.refresh),
              ),
              const SizedBox(width: 4),
            ],
            Tooltip(
              message: tr('windows.sourcePages.enable'),
              child: Switch(
                value: source['enabled'] as bool,
                onChanged: saving ? null : (v) => save(id, 'set_source_enabled', {'source_id': id, 'enabled': v}),
              ),
            ),
            const SizedBox(width: 12),
            Icon(expanded.contains(id) ? Icons.expand_less : Icons.expand_more),
          ],
        ),
        subtitle: Text(
          '${tr(source['enabled'] == true ? 'windows.sourcePages.enabled' : 'windows.sourcePages.disabled')} · '
          '${running ? tr(task!.cancelRequested ? 'windows.sourcePages.cancelling' : 'windows.sourcePages.updating') : task?.error != null ? '${task!.error}' : statusLabel(source['status'])}\n'
          '${tr('windows.sourcePages.checked', {'time': sourceTime(source['checked_at'])})}',
        ),
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                const Divider(height: 24),
                if (source['script'] is Map) ...[
                  if (source['origin'] == 'builtin') ...[
                    Text(tr('windows.sourcePages.builtInNote')),
                    leftAligned(TextButton(key: PageStorageKey('source:$id:view-script'), onPressed: saving ? null : () => editScript(id, true), child: Text(tr('windows.sourcePages.viewScript')))),
                  ] else
                    Wrap(spacing: 8, children: [
                      TextButton(onPressed: saving ? null : () => editScript(id), child: Text(tr('windows.sourcePages.editScript'))),
                      TextButton(key: PageStorageKey('source:$id:remove'), onPressed: saving || running ? null : () => removeSource(id, source['name'] as String), child: Text(tr('windows.sourcePages.deleteSource'))),
                    ]),
                ],
                if (errors[id] != null) SelectableText(tr('windows.sourcePages.failed', {'error': errors[id]}), key: PageStorageKey('source:$id:save-error')),
                if (running) TaskSummary(task: task!),
                if (!fallback) ...[
                  Text(tr('windows.sourcePages.automaticUpdates')),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 12, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      SizedBox(
                        width: 200,
                        child: Semantics(
                          label: tr('windows.sourcePages.updateIntervalHours'),
                          child: TextFormField(
                            key: PageStorageKey('$id:interval:${source['interval_hours']}'),
                            initialValue: '${source['interval_hours']}',
                            keyboardType: TextInputType.number,
                            decoration: InputDecoration(suffixText: tr('windows.sourcePages.hours'), hintText: tr('windows.sourcePages.updateInterval')),
                            enabled: !saving,
                            onChanged: (v) => intervals[id] = v,
                          ),
                        ),
                      ),
                      TextButton(
                        onPressed: saving
                            ? null
                            : () {
                                final v = int.tryParse(intervals[id] ?? '${source['interval_hours']}');
                                if (v == null || v < 0) {
                                  setState(() => errors[id] = tr('windows.sourcePages.intervalValidation'));
                                  return;
                                }
                                save(id, 'set_source_update_interval', {'source_id': id, 'interval_hours': v});
                              },
                        child: Text(tr('windows.sourcePages.saveInterval')),
                      ),
                      Text(tr('windows.sourcePages.intervalZero'), style: Theme.of(context).textTheme.bodySmall),
                    ],
                  ),
                  const SizedBox(height: 16),
                ],
                TextFormField(
                  key: PageStorageKey('$id:name:${source['name']}'),
                  initialValue: source['name'] as String,
                  enabled: !saving,
                  decoration: InputDecoration(labelText: tr('windows.sourcePages.sourceName'), errorText: names[id]?.trim().isEmpty == true ? tr('windows.sourcePages.sourceNameRequired') : null),
                  onChanged: (v) => setState(() => names[id] = v),
                ),
                leftAligned(TextButton(
                  onPressed: saving || (names[id] ?? '').trim().isEmpty || names[id]?.trim() == source['name']
                      ? null
                      : () => save(id, 'set_source_name', {'source_id': id, 'name': names[id]}),
                  child: Text(tr('windows.sourcePages.saveName')),
                )),
                const SizedBox(height: 16),
                Wrap(
                  spacing: 16, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(tr('windows.sourcePages.indexSummary', {'count': source['entry_count'], 'coverage': tr(source['complete'] == true ? 'windows.sourcePages.coverageFull' : 'windows.sourcePages.coveragePartial')})),
                    if (!fallback)
                      refreshActionButton(
                        onPressed: running || saving ? null : () => _updateSource(id),
                        label: tr('windows.sourcePages.updateIndex'),
                      ),
                  ],
                ),
                const SizedBox(height: 8),
                borderlessExpansionTile(
                  tilePadding: EdgeInsets.zero, childrenPadding: const EdgeInsets.only(bottom: 8),
                  expandedAlignment: Alignment.centerLeft, expandedCrossAxisAlignment: CrossAxisAlignment.start,
                  key: PageStorageKey('source:$id:details'),
                  title: Text(tr('windows.sourcePages.scheduleDetails')),
                  children: [
                    SelectableText(
                      tr('windows.sourcePages.scheduleSummary', {
                        'last': sourceTime(source['cached_at']),
                        'next': sourceTime(source['next_due_at']),
                        'source': source['revision'],
                        'settings': widget.model.settingsRevision ?? tr('windows.sourcePages.unknown'),
                        'pageHosts': hosts('page_hosts'),
                        'downloadHosts': hosts('download_hosts'),
                      }),
                      key: PageStorageKey('source:$id:details-text'),
                    ),
                    for (final page in source['pages'] as List) TextButton(onPressed: () => open(page as String), child: Text(page)),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class GameSourcesPage extends StatefulWidget {
  const GameSourcesPage({super.key, required this.model, required this.row});
  final AppModel model;
  final GameRow row;
  @override
  State<GameSourcesPage> createState() => _GameSourcesPageState();
}

class _GameSourcesPageState extends State<GameSourcesPage> {
  List<Map<String, dynamic>>? sources;
  Object? error;
  bool saving = false;

  @override
  void initState() {
    super.initState();
    load();
  }

  Future<void> load() async {
    try {
      final value = await widget.model.gameSources(widget.row.id);
      if (mounted) setState(() { sources = value; error = null; });
    } catch (f) {
      if (mounted) setState(() => error = f);
    }
  }

  Future<void> toggle(String id, bool subscribed) async {
    setState(() { saving = true; error = null; });
    try {
      await widget.model.mutate('set_game_source', {'instance_id': widget.row.id, 'source_id': id, 'subscribed': subscribed});
      await load();
    } catch (f) {
      if (mounted) setState(() => error = f);
    } finally {
      if (mounted) setState(() => saving = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final task = widget.model.tasks.sources['rematch_game:instance:${widget.row.id}'];
    return ListView(
      key: PageStorageKey('${widget.row.id}:subscriptions'),
      padding: const EdgeInsets.all(20),
      children: [
        Text(tr('windows.sourcePages.subscriptionDescription')),
        if (error != null) ...[SelectableText(tr('windows.sourcePages.subscriptionFailed', {'error': error})), TextButton(onPressed: load, child: Text(tr('windows.sourcePages.reloadSubscriptions')))],
        if (sources == null && error == null) const LinearProgressIndicator(),
        for (final s in sources ?? const <Map<String, dynamic>>[])
          SwitchListTile(
            title: Text(s['name'] as String),
            subtitle: Text(s['enabled'] == true ? tr('windows.sourcePages.globallyEnabled') : tr('windows.sourcePages.globallyDisabled')),
            value: s['subscribed'] as bool,
            onChanged: saving ? null : (v) => toggle(s['id'] as String, v),
          ),
        const SizedBox(height: 24),
        OutlinedButton(
          onPressed: saving || task?.running == true ? null : () => widget.model.rematch(widget.row),
          child: Text(tr('windows.sourcePages.rematchGame')),
        ),
        if (task?.running == true) TaskSummary(task: task!),
      ],
    );
  }
}
