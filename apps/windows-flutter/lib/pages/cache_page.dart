import 'package:flutter/material.dart';

import '../host/core_client.dart';
import '../i18n/app_i18n.dart';
import '../models/cache_model.dart';
import 'common_ui.dart';

String cacheSize(num bytes) => formatBinaryBytes(bytes);

String cacheError(Object error) =>
    error is CoreError && error.code == 'installer_busy' ? tr('windows.cache.busy') : '$error';

class CachePage extends StatefulWidget {
  const CachePage({super.key, required this.model, this.sourceTaskRunning = false});
  final CacheModel model;
  final bool sourceTaskRunning;
  @override
  State<CachePage> createState() => _CachePageState();
}

class _CachePageState extends State<CachePage> {
  @override
  void initState() {
    super.initState();
    if (widget.model.download.inventory == null && !widget.model.download.cleaning) widget.model.refresh();
    if (widget.model.game.inventory == null && !widget.model.game.cleaning) widget.model.refreshGame();
  }

  Future<void> _confirmAndRun(String title, String content, String label, Future<void> Function() action) async {
    if (await confirmDialog(context, title: title, content: SingleChildScrollView(child: Text(content)), confirmLabel: label)) {
      await action();
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.model,
    builder: (ctx, _) {
      Localizations.localeOf(ctx);
      final m = widget.model, theme = Theme.of(ctx).textTheme;
      return settingsList(ctx, 'cache', tr('windows.cache.title'), tr('windows.cache.description'), [
        const SizedBox(height: 32),
        Text(tr('windows.cache.downloadTitle'), style: theme.titleMedium),
        const SizedBox(height: 16),
        _buildCard(
          ctx, m.download, 'download',
          tr('windows.cache.downloadDescription'), tr('windows.cache.clear'), null, m.refresh,
          () => _confirmAndRun(tr('windows.cache.confirmDownload'), tr('windows.cache.confirmDownloadDetail'), tr('windows.cache.clear'), m.cleanup),
        ),
        const SizedBox(height: 32),
        Text(tr('windows.cache.gameTitle'), style: theme.titleMedium),
        const SizedBox(height: 16),
        _buildCard(
          ctx, m.game, 'game',
          tr('windows.cache.gameDescription'), tr('windows.cache.clearGame'),
          widget.sourceTaskRunning ? tr('windows.cache.sourceBusy') : null, m.refreshGame,
          () => _confirmAndRun(tr('windows.cache.confirmGame'), tr('windows.cache.confirmGameDetail'), tr('windows.cache.clearGame'), m.cleanupGame),
        ),
        const SizedBox(height: 28),
        Text(tr('windows.cache.keptTitle'), style: theme.titleMedium),
        const SizedBox(height: 12),
        Text(tr('windows.cache.kept'), style: const TextStyle(height: 1.8)),
        const SizedBox(height: 20),
        Text(tr('windows.cache.wait')),
      ]);
    },
  );

  Widget _buildCard(
    BuildContext context, CacheBucket bucket, String sectionKey, String description, String actionLabel,
    String? blockedHint, Future<void> Function() onRefresh, Future<void> Function() onCleanup,
  ) {
    final inv = bucket.inventory, diag = inv?['diagnostics'] as List? ?? [];
    final res = bucket.result, failures = res?['failures'] as List? ?? [];
    final resultText = res == null ? null : switch (res['status']) {
      'completed' => tr('windows.cache.completed', {'size': cacheSize(res['removed_bytes'] as num)}),
      'partial' => tr('windows.cache.partial', {'size': cacheSize(res['removed_bytes'] as num)}),
      'busy' => tr('windows.cache.busy'),
      _ => tr('windows.cache.failedResult', {'size': cacheSize(res['removed_bytes'] as num)}),
    };
    final busy = bucket.cleaning || bucket.loading;
    return paddedCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(tr('windows.cache.usage')),
          const SizedBox(height: 12),
          if (bucket.loading)
            Text(tr('windows.cache.counting'))
          else if (bucket.inventoryError != null) ...[
            Text(tr('windows.cache.usageFailed')),
            SelectableText(cacheError(bucket.inventoryError!)),
          ] else if (inv != null) ...[
            Text(cacheSize(inv['total_bytes'] as num), style: Theme.of(context).textTheme.displaySmall),
            Text(diag.isNotEmpty ? tr('windows.cache.partialCount', {'count': inv['entries']}) : inv['entries'] == 0 ? tr('windows.cache.empty') : tr('windows.cache.count', {'count': inv['entries']})),
            if (diag.isNotEmpty) _details('$sectionKey:inventory-details', tr('windows.cache.inventoryDetails'), diag),
          ],
          const SizedBox(height: 12),
          refreshActionButton(onPressed: busy ? null : onRefresh, label: tr('windows.cache.refresh')),
          const Divider(height: 32),
          Text(description),
          const SizedBox(height: 20),
          Wrap(
            spacing: 16, runSpacing: 12, crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              FilledButton(onPressed: busy || blockedHint != null ? null : onCleanup, child: Text(bucket.cleaning ? tr('windows.cache.cleaning') : actionLabel)),
              Text(tr('windows.cache.actualSize')),
            ],
          ),
          if (blockedHint != null) ...[const SizedBox(height: 12), Text(blockedHint)],
          if (resultText != null || bucket.cleanupError != null) ...[
            const SizedBox(height: 20),
            Semantics(liveRegion: true, child: SelectableText(resultText ?? tr('windows.cache.cleanupFailed', {'error': cacheError(bucket.cleanupError!)}))),
            if (failures.isNotEmpty) _details('$sectionKey:failure-details', tr('windows.cache.failureDetails'), failures),
            if (bucket.cleanupError != null || res?['status'] != 'completed')
              TextButton(onPressed: busy || blockedHint != null ? null : onCleanup, child: Text(tr('windows.cache.retry'))),
          ],
        ],
      ),
    );
  }

  Widget _details(String keyPrefix, String title, List failures) => ExpansionTile(
    key: PageStorageKey(keyPrefix),
    tilePadding: EdgeInsets.zero,
    title: Text(title),
    children: [
      for (final (i, f) in failures.indexed)
        Align(alignment: Alignment.centerLeft, child: SelectableText('${f['code']}：${f['detail'] ?? ''}', key: PageStorageKey('$keyPrefix:$i'))),
    ],
  );
}
