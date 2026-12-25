import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher.dart';

import '../host/app_lifecycle.dart';
import '../i18n/app_i18n.dart';
import '../host/app_update.dart';

class AppUpdatePanel extends StatefulWidget {
  const AppUpdatePanel({super.key, required this.update, required this.lifecycle, required this.child});
  final AppUpdate update;
  final AppLifecycle lifecycle;
  final Widget child;
  @override
  State<AppUpdatePanel> createState() => _AppUpdatePanelState();
}

class _AppUpdatePanelState extends State<AppUpdatePanel> {
  bool applying = false;
  Object? error;

  @override
  void initState() {
    super.initState();
    unawaited(widget.update.initialize());
  }

  Future<void> apply() async {
    final update = widget.update;
    if (widget.lifecycle.tasks?.active.isNotEmpty == true) {
      setState(() => error = tr('windows.appUpdate.activeTasks'));
      return;
    }
    setState(() { applying = true; error = null; });
    Directory? work;
    try {
      widget.lifecycle.tasks?.closing = true;
      work = await update.prepare();
      final notices = await widget.lifecycle.shutdown();
      if (notices.isNotEmpty) throw StateError(notices.join('\n'));
      await File('${work.path}/apply.json').writeAsString('{}', flush: true);
      await widget.lifecycle.finishExit();
      if (widget.lifecycle.error != null) throw StateError('${widget.lifecycle.error}');
    } catch (e) {
      if (work != null) await File('${work.path}/abort.json').writeAsString('{}', flush: true);
      widget.lifecycle.returnToApp();
      update.recordApplyFailure(e);
      if (mounted) setState(() { error = e; applying = false; });
    }
  }

  Future<void> showUpdates() async {
    setState(() => error = null);
    await showDialog<void>(
      context: context,
      builder: (dialogCtx) => StatefulBuilder(
        builder: (ctx, refresh) => ListenableBuilder(
          listenable: widget.update,
          builder: (ctx, _) {
            Localizations.localeOf(ctx);
            final u = widget.update, state = u.result['state'];
            return AlertDialog(
              title: Text(tr('windows.appUpdate.title')),
              content: SizedBox(
                width: 560,
                child: SingleChildScrollView(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(tr('windows.appUpdate.current', {'value': u.current})),
                      if (u.outcome != null) ...[
                        const SizedBox(height: 12),
                        SelectableText(u.outcome!['state'] == 'completed'
                            ? tr('windows.appUpdate.lastComplete', {'value': u.outcome!['version']})
                            : tr('windows.appUpdate.lastResult', {'value': appUpdateErrorText(u.outcome!['error'] ?? u.outcome!['message'])})),
                        const Divider(height: 24),
                      ],
                      if (state == 'checking') Text(tr('windows.appUpdate.checkingRelease')),
                      if (state == 'up_to_date') Text(tr('windows.appUpdate.upToDate')),
                      if (state == 'failed' || state == 'unavailable') ...[
                        SelectableText(state == 'failed' ? tr('windows.appUpdate.operationFailed', {'value': appUpdateErrorText(u.result['error'])}) : '${u.result['error']}'),
                        if (state == 'failed')
                          TextButton(
                            onPressed: () {
                              refresh(() => error = null);
                              unawaited(u.check(manual: true));
                            },
                            child: Text(tr('windows.appUpdate.recheck')),
                          ),
                      ],
                      if (error != null && state != 'failed') SelectableText(appUpdateErrorText(error)),
                      if (state == 'available' || state == 'ready') ...[
                        Text('${u.current} → ${u.result['tag']} · ${u.result['published_at'] ?? ''}'),
                        SelectableText('${u.result['notes']}'),
                        Wrap(spacing: 12, runSpacing: 8, children: [
                          FilledButton(
                            onPressed: applying
                                ? null
                                : () async {
                                    if (state == 'ready') {
                                      final pending = apply();
                                      refresh(() {});
                                      await pending;
                                      if (ctx.mounted) refresh(() {});
                                    } else {
                                      await u.download();
                                    }
                                  },
                            child: Text(applying ? tr('windows.appUpdate.preparing') : state == 'ready' ? tr('windows.appUpdate.restartAndUpdate') : tr('windows.appUpdate.download')),
                          ),
                          TextButton(onPressed: applying ? null : () => launchUrl(Uri.parse(u.result['page'] as String)), child: Text(tr('windows.appUpdate.viewRelease'))),
                          TextButton(
                            onPressed: applying
                                ? null
                                : () async {
                                    await u.skip();
                                    if (dialogCtx.mounted) Navigator.pop(dialogCtx);
                                  },
                            child: Text(tr('windows.appUpdate.skip')),
                          ),
                        ]),
                      ],
                      if (state == 'downloading') ...[
                        const SizedBox(height: 16),
                        Text(u.downloadLabel),
                        const SizedBox(height: 8),
                        LinearProgressIndicator(value: u.total > 0 ? (u.bytes / u.total).clamp(0.0, 1.0) : null, semanticsLabel: u.downloadLabel),
                        const SizedBox(height: 8),
                        Text(u.total > 0
                            ? '${(u.bytes / u.total * 100).clamp(0, 100).toStringAsFixed(0)}% · ${_downloadSize(u.bytes)} / ${_downloadSize(u.total)}'
                            : tr('windows.appUpdate.downloaded', {'value': _downloadSize(u.bytes)})),
                        TextButton(onPressed: u.cancelDownload, child: Text(tr('windows.appUpdate.cancelDownload'))),
                      ],
                    ],
                  ),
                ),
              ),
              actions: [TextButton(onPressed: applying ? null : () => Navigator.pop(dialogCtx), child: Text(tr('windows.appUpdate.close')))],
            );
          },
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.update,
    builder: (ctx, _) {
      Localizations.localeOf(ctx);
      final u = widget.update, state = u.result['state'];
      final label = switch (state) {
        'downloading' => '${u.downloadLabel} · ${_downloadSize(u.bytes)}',
        'ready' => tr('windows.appUpdate.ready', {'value': u.result['tag']}),
        'failed' => tr('windows.appUpdate.failed', {'value': u.result['tag']}),
        'checking' => tr('windows.appUpdate.checking', {'value': u.result['tag']}),
        _ => tr('windows.appUpdate.available', {'value': u.result['tag']}),
      };
      return AppUpdateScope(
        update: u,
        showDetails: showUpdates,
        child: Column(children: [
          Expanded(child: widget.child),
          if (u.hasUpdate && !u.skipped)
            Material(
              key: const ValueKey('app-update-banner'),
              color: Theme.of(ctx).colorScheme.surfaceContainer,
              child: SafeArea(
                top: false,
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                  child: Row(children: [
                    Expanded(child: Text(applying ? tr('windows.appUpdate.preparing') : label)),
                    TextButton(
                      onPressed: applying ? null : showUpdates,
                      child: Text(switch (state) {
                        'downloading' => tr('windows.appUpdate.viewProgress'), 'ready' => tr('windows.appUpdate.restartUpdate'), 'failed' => tr('windows.appUpdate.viewDetails'), _ => tr('windows.appUpdate.viewUpdate'),
                      }),
                    ),
                  ]),
                ),
              ),
            ),
        ]),
      );
    },
  );
}

class AppUpdateScope extends InheritedWidget {
  const AppUpdateScope({super.key, required this.update, required this.showDetails, required super.child});
  final AppUpdate update;
  final VoidCallback showDetails;
  static AppUpdateScope? maybeOf(BuildContext context) => context.dependOnInheritedWidgetOfExactType<AppUpdateScope>();
  @override
  bool updateShouldNotify(AppUpdateScope old) => update != old.update;
}

String _downloadSize(int b) => b < 1024 ? '$b B' : b < 1048576 ? '${(b / 1024).toStringAsFixed(1)} KB' : '${(b / 1048576).toStringAsFixed(1)} MB';
