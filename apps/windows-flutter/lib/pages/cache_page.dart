import 'package:flutter/material.dart';

import '../host/core_client.dart';
import '../models/cache_model.dart';
import 'common_ui.dart';

String cacheSize(num bytes) => formatBinaryBytes(bytes);

String cacheError(Object error) =>
    error is CoreError && error.code == 'installer_busy' ? '有安装任务正在使用缓存，请任务结束后重试。' : '$error';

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
      final m = widget.model, theme = Theme.of(ctx).textTheme;
      return ListView(
        key: const PageStorageKey('settings-cache'),
        padding: const EdgeInsets.all(28),
        children: [
          Text('缓存管理', style: theme.headlineSmall),
          const SizedBox(height: 8),
          const Text('释放本机空间，保留游戏文件、已安装补丁与订阅配置。'),
          const SizedBox(height: 32),
          Text('下载与临时缓存', style: theme.titleMedium),
          const SizedBox(height: 16),
          _buildCard(
            ctx, m.download, 'download',
            '清理下载包、处理缓存和临时报告。再次安装时可能需要重新下载补丁。', '清理缓存', null, m.refresh,
            () => _confirmAndRun('清理下载与临时缓存？', '将删除下载包、处理缓存和临时报告。再次安装可能需要重新下载补丁。\n\n游戏、已安装补丁、来源与订阅配置、安装恢复材料会保留。', '清理缓存', m.cleanup),
          ),
          const SizedBox(height: 32),
          Text('本地游戏数据缓存', style: theme.titleMedium),
          const SizedBox(height: 16),
          _buildCard(
            ctx, m.game, 'game',
            '清理本地缓存的订阅源索引、游戏详情、匹配结果和更新状态记录。清理后需要重新刷新来源或匹配游戏。', '清理游戏缓存',
            widget.sourceTaskRunning ? '有订阅源更新或游戏匹配任务正在进行，请任务结束后重试。' : null, m.refreshGame,
            () => _confirmAndRun('清理本地游戏数据缓存？', '将删除本地缓存的订阅源索引、游戏详情、匹配结果和更新状态记录。清理后需要重新更新订阅源或匹配游戏。\n\n游戏文件、已安装补丁、来源启用与自动更新设置、游戏订阅关系及自定义导入脚本会保留。', '清理游戏缓存', m.cleanupGame),
          ),
          const SizedBox(height: 28),
          Text('清理时会保留', style: theme.titleMedium),
          const SizedBox(height: 12),
          const Text('已安装的补丁与游戏文件\n全局来源与游戏订阅配置（含自定义导入脚本）\n未完成安装所需的恢复材料', style: TextStyle(height: 1.8)),
          const SizedBox(height: 20),
          const Text('安装任务或订阅任务正在运行时，请等待任务结束后再清理对应缓存。'),
        ],
      );
    },
  );

  Widget _buildCard(
    BuildContext context, CacheBucket bucket, String sectionKey, String description, String actionLabel,
    String? blockedHint, Future<void> Function() onRefresh, Future<void> Function() onCleanup,
  ) {
    final inv = bucket.inventory, diag = inv?['diagnostics'] as List? ?? [];
    final res = bucket.result, failures = res?['failures'] as List? ?? [];
    final resultText = res == null ? null : switch (res['status']) {
      'completed' => '清理完成，已释放 ${cacheSize(res['removed_bytes'] as num)}',
      'partial' => '部分清理完成，已释放 ${cacheSize(res['removed_bytes'] as num)}；部分项目未清理，请查看详情后重试。',
      'busy' => '有安装任务正在使用缓存，请任务结束后重试。',
      _ => '缓存清理失败，已释放 ${cacheSize(res['removed_bytes'] as num)}，请查看详情。',
    };
    final busy = bucket.cleaning || bucket.loading;
    return paddedCard(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Text('缓存占用'),
          const SizedBox(height: 12),
          if (bucket.loading)
            const Text('正在统计…')
          else if (bucket.inventoryError != null) ...[
            const Text('占用读取失败'),
            SelectableText(cacheError(bucket.inventoryError!)),
          ] else if (inv != null) ...[
            Text(cacheSize(inv['total_bytes'] as num), style: Theme.of(context).textTheme.displaySmall),
            Text(diag.isNotEmpty ? '部分文件无法统计 · 已统计 ${inv['entries']} 项' : inv['entries'] == 0 ? '暂无需要清理的缓存' : '共 ${inv['entries']} 项'),
            if (diag.isNotEmpty) _details('$sectionKey:统计详情', '统计详情', diag),
          ],
          const SizedBox(height: 12),
          refreshActionButton(onPressed: busy ? null : onRefresh, label: '刷新占用'),
          const Divider(height: 32),
          Text(description),
          const SizedBox(height: 20),
          Wrap(
            spacing: 16, runSpacing: 12, crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              FilledButton(onPressed: busy || blockedHint != null ? null : onCleanup, child: Text(bucket.cleaning ? '正在清理…' : actionLabel)),
              const Text('实际释放大小以清理结果为准'),
            ],
          ),
          if (blockedHint != null) ...[const SizedBox(height: 12), Text(blockedHint)],
          if (resultText != null || bucket.cleanupError != null) ...[
            const SizedBox(height: 20),
            Semantics(liveRegion: true, child: SelectableText(resultText ?? '清理失败：${cacheError(bucket.cleanupError!)}')),
            if (failures.isNotEmpty) _details('$sectionKey:未清理项详情', '未清理项详情', failures),
            if (bucket.cleanupError != null || res?['status'] != 'completed')
              TextButton(onPressed: busy || blockedHint != null ? null : onCleanup, child: const Text('重试清理')),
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
