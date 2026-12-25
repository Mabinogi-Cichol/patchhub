import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../i18n/app_i18n.dart';
import '../host/core_task.dart';
import '../host/steam_artwork.dart';
import '../models/app_model.dart';
import '../presentation/desktop_toolbar.dart';
import '../presentation/game_artwork.dart';
import '../presentation/library_presentation.dart';

String byteCount(int b) => b >= 1000000000
    ? '${(b / 1000000000).toStringAsFixed(2)} GB'
    : b >= 1000000
    ? '${(b / 1000000).toStringAsFixed(1)} MB'
    : b >= 1000
    ? '${(b / 1000).toStringAsFixed(1)} KB'
    : '$b B';

String installStage(dynamic stage, dynamic substage) => tr({
  'connecting': 'windows.install.connecting', 'downloading': 'windows.install.downloading', 'validating': 'windows.install.validating',
  'reading_archive': 'windows.install.readingArchive', 'extracting': 'windows.install.extracting', 'planning': 'windows.install.planning',
  'applying': 'windows.install.writing', 'rolling_back': 'windows.install.rollingBack', 'cleanup': 'windows.install.cleanup',
  'backing_up': 'windows.install.backingUp', 'writing': 'windows.install.writing', 'committing': 'windows.install.committing',
}[substage ?? stage] ?? 'windows.install.starting');

Future<String?> showInstallDialog(
  BuildContext context, {
  required AppModel model,
  required CoreTask task,
  required String game,
  required String patch,
  Future<SteamArtwork>? artwork,
}) => showDialog<String>(
  context: context,
  barrierDismissible: false,
  useSafeArea: false,
  builder: (_) => Column(children: [
    const DesktopToolbar(actions: []),
    Expanded(child: InstallDialog(model: model, task: task, game: game, patch: patch, artwork: artwork)),
  ]),
);

class InstallDialog extends StatefulWidget {
  const InstallDialog({super.key, required this.model, required this.task, required this.game, required this.patch, this.artwork});
  final AppModel model;
  final CoreTask task;
  final String game, patch;
  final Future<SteamArtwork>? artwork;
  @override
  State<InstallDialog> createState() => _InstallDialogState();
}

class _InstallDialogState extends State<InstallDialog> {
  StreamSubscription<void>? subscription;
  Object? refreshError;
  bool refreshing = false, refreshSkipped = false;
  final emptyArtwork = Future.value(const SteamArtwork());

  @override
  void initState() {
    super.initState();
    subscription = widget.task.changes.listen((_) {
      if (mounted) setState(() {});
    });
    afterTask();
  }

  Future<void> afterTask() async {
    await widget.task.done;
    if (!mounted) return;
    if (widget.model.tasks.closing) {
      setState(() => refreshSkipped = true);
      return;
    }
    setState(() => refreshing = true);
    try {
      final r = await widget.model.installationRefresh(widget.task);
      refreshError = r.projectionError ?? r.recordsError;
    } catch (f) {
      refreshError = f;
    }
    if (mounted) setState(() => refreshing = false);
  }

  @override
  void dispose() {
    subscription?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final task = widget.task, outcome = task.result as Map?;
    final needsRecovery = outcome?['state'] == 'needs_recovery' || outcome?['recovery']?['required'] == true;
    final reasonCode = outcome?['cause']?['code'] ?? outcome?['error'] ?? outcome?['cause']?['kind'];
    final reason = switch (reasonCode) {
      'cancelled_incomplete' => tr('windows.install.cancelled'),
      'install_incomplete' => tr('windows.install.incomplete'),
      _ => statusLabel(reasonCode),
    };
    final title = task.running
        ? tr('windows.install.progress')
        : needsRecovery
        ? tr('windows.install.historyIncomplete')
        : task.error != null
        ? tr(const {'cancelled', 'task_cancelled', 'download_cancelled'}.contains(task.error!.code) ? 'windows.install.cancelled' : 'windows.install.incomplete')
        : outcome?['cause']?['code'] == 'cancelled_incomplete'
        ? tr('windows.install.cancelledIncomplete')
        : switch (outcome?['disposition']) {
            'completed' => tr(outcome?['direct'] == true ? 'windows.install.extracted' : 'windows.install.completed'),
            'cancelled' => tr('windows.install.cancelled'),
            _ => tr('windows.install.failed'),
          };
    final p = task.progress;
    final totalBytes = p?['total_bytes'] as int?, totalFiles = p?['total_files'] as int?;
    final doneBytes = p?['bytes_done'] as int? ?? 0, doneFiles = p?['files_done'] as int? ?? 0;
    final downloading = p?['stage'] == 'downloading';
    final fraction = totalBytes != null && totalBytes > 0
        ? (doneBytes / totalBytes).clamp(0.0, 1.0)
        : !downloading && totalFiles != null && totalFiles > 0 ? (doneFiles / totalFiles).clamp(0.0, 1.0) : null;
    void escape() => task.running ? task.cancel() : Navigator.of(context).pop();
    final theme = Theme.of(context), scheme = theme.colorScheme;
    final hint = task.cancelRequested
        ? tr('windows.install.processingModified')
        : switch (p?['substage'] ?? p?['stage']) {
            'downloading' => tr('windows.install.afterDownload'),
            'validating' => tr('windows.install.afterValidation'),
            'rolling_back' => tr('windows.install.waitRollback'),
            _ => null,
          };
    final details = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(widget.game, style: theme.textTheme.titleLarge?.copyWith(fontSize: 20, fontWeight: FontWeight.w600)),
        const SizedBox(height: 8),
        Text(tr('windows.install.patch', {'patch': widget.patch})),
        const SizedBox(height: 28),
        if (task.running) ...[
          Text(task.cancelRequested ? tr('windows.install.cancelling') : installStage(p?['stage'], p?['substage'])),
          const SizedBox(height: 14),
          Row(children: [
            Expanded(
              child: LinearProgressIndicator(
                value: fraction, minHeight: 10, borderRadius: BorderRadius.circular(5),
                backgroundColor: scheme.onSurface.withValues(alpha: 0.18), stopIndicatorRadius: 0, trackGap: 0, semanticsLabel: tr('windows.install.progress'),
              ),
            ),
            if (fraction != null) ...[const SizedBox(width: 12), Text('${(fraction * 100).round()}%')],
          ]),
          const SizedBox(height: 8),
          if (downloading || totalBytes != null || doneBytes > 0)
            Text(totalBytes != null ? '${byteCount(doneBytes)} / ${byteCount(totalBytes)}' : tr('windows.install.processedBytes', {'bytes': byteCount(doneBytes)})),
          if (downloading) ...[
            const SizedBox(height: 12),
            Text(task.downloadRate.bytesPerSecond != null ? tr('windows.install.speed', {'speed': byteCount(task.downloadRate.bytesPerSecond!.round())}) : tr('windows.install.calculatingSpeed')),
          ] else ...[
            Text(totalFiles != null ? tr('windows.install.fileCount', {'done': doneFiles, 'total': totalFiles}) : tr('windows.install.processedFiles', {'count': doneFiles})),
            if (p?['current_file'] != null) SelectableText(p!['current_file'] as String),
          ],
          if (hint != null) ...[const SizedBox(height: 12), Text(hint, style: TextStyle(color: scheme.onSurfaceVariant))],
        ] else ...[
          if (task.error != null) SelectableText(tr('windows.records.reason', {'error': task.error})),
          if (outcome != null) ...[
            Text(tr('windows.install.fileStatus', {'status': statusLabel(outcome['state'])})),
            if (reasonCode != null) SelectableText(tr('windows.install.reason', {'reason': reason})),
            if (outcome['error'] != null && outcome['error'] != reasonCode) SelectableText(statusLabel(outcome['error'])),
            if (outcome['cause']?['detail'] != null) SelectableText('${outcome['cause']['detail']}'),
            if (outcome['direct'] == true && outcome['state'] == 'failed')
              Text(tr('windows.install.directIncomplete')),
            if (outcome['recovery']?['detail'] != null) SelectableText('${outcome['recovery']['detail']}'),
            for (final f in outcome['cleanup']['failures'] as List) SelectableText(tr('windows.install.cleanupIncomplete', {'code': f['code'], 'detail': f['detail'] ?? ''})),
            if (needsRecovery) Text(tr('windows.install.historyReadonly')),
            ExpansionTile(title: Text(tr('windows.install.operationDetails')), children: [SelectableText(jsonEncode(outcome))]),
          ],
          if (refreshing) Padding(padding: const EdgeInsets.only(top: 12), child: Text(tr('windows.install.refreshing'))),
          if (refreshSkipped) Text(tr('windows.install.refreshSkipped')),
          if (refreshError != null) SelectableText(tr(outcome?['disposition'] == 'completed' ? 'windows.install.completedRefreshFailed' : 'windows.install.endedRefreshFailed', {'error': refreshError})),
        ],
        if (task.controlError != null) SelectableText(tr('windows.install.cancelFailed', {'error': task.controlError})),
        if (task.diagnostics.isNotEmpty) ExpansionTile(title: Text(tr('windows.install.diagnostics')), children: [SelectableText(task.diagnostics)]),
      ],
    );

    return CallbackShortcuts(
      bindings: {const SingleActivator(LogicalKeyboardKey.escape): escape},
      child: Focus(
        autofocus: true,
        child: PopScope(
          canPop: !task.running,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop && task.running) task.cancel();
          },
          child: Dialog(
            backgroundColor: scheme.surface,
            surfaceTintColor: Colors.transparent,
            insetPadding: const EdgeInsets.all(24),
            shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16), side: BorderSide(color: scheme.outlineVariant)),
            clipBehavior: Clip.antiAlias,
            child: SizedBox(
              width: 640,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Padding(
                    padding: const EdgeInsets.fromLTRB(28, 16, 12, 16),
                    child: Row(children: [
                      Expanded(
                        child: Semantics(namesRoute: true, header: true, child: Text(title, style: theme.textTheme.headlineSmall?.copyWith(fontWeight: FontWeight.w600))),
                      ),
                      IconButton(
                        tooltip: tr(task.running ? 'windows.install.cancel' : 'windows.install.close'),
                        onPressed: task.running && task.cancelRequested ? null : escape,
                        icon: const Icon(Icons.close, size: 20),
                      ),
                    ]),
                  ),
                  Flexible(
                    child: SingleChildScrollView(
                      padding: const EdgeInsets.fromLTRB(28, 0, 28, 36),
                      child: DefaultTextStyle.merge(
                        style: TextStyle(fontSize: 16, height: 1.5, color: scheme.onSurface),
                        child: LayoutBuilder(
                          builder: (_, c) {
                            final compact = c.maxWidth < 480;
                            return Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
                              ClipRRect(
                                borderRadius: BorderRadius.circular(6),
                                child: SizedBox(
                                  width: compact ? 64 : 84, height: compact ? 86 : 112,
                                  child: GameArtwork(artwork: widget.artwork ?? emptyArtwork, kind: ArtworkKind.cover),
                                ),
                              ),
                              SizedBox(width: compact ? 16 : 24),
                              Expanded(child: details),
                            ]);
                          },
                        ),
                      ),
                    ),
                  ),
                  Divider(height: 1, color: scheme.outlineVariant),
                  Padding(
                    padding: const EdgeInsets.fromLTRB(28, 20, 20, 20),
                    child: OverflowBar(
                      alignment: MainAxisAlignment.end,
                      overflowAlignment: OverflowBarAlignment.end,
                      spacing: 12,
                      overflowSpacing: 12,
                      children: task.running
                          ? [
                              OutlinedButton(
                                style: OutlinedButton.styleFrom(
                                  minimumSize: const Size(140, 44), visualDensity: VisualDensity.standard,
                                  textStyle: const TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
                                ),
                                onPressed: task.cancelRequested ? null : task.cancel,
                                child: Text(tr(task.cancelRequested ? 'windows.install.cancellingShort' : 'windows.install.cancel')),
                              ),
                            ]
                          : [
                              TextButton(onPressed: () => Navigator.of(context).pop('records'), child: Text(tr('windows.install.viewRecords'))),
                              FilledButton(onPressed: () => Navigator.of(context).pop(), child: Text(tr('windows.install.close'))),
                            ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
