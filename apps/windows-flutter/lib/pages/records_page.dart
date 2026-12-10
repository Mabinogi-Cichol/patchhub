import 'package:flutter/material.dart';

import '../models/app_model.dart';
import '../models/library.dart';
import '../presentation/library_presentation.dart';
import 'common_ui.dart';
import 'source_pages.dart' show sourceTime;

bool needsRecovery(Map<String, dynamic> transaction) => transaction['can_finalize_interrupted_direct'] == true;

class RecordsPage extends StatefulWidget {
  const RecordsPage({super.key, required this.model, required this.row, this.selectedTransactionId});
  final AppModel model;
  final GameRow row;
  final String? selectedTransactionId;
  @override
  State<RecordsPage> createState() => _RecordsPageState();
}

class _RecordsPageState extends State<RecordsPage> {
  bool busy = false, refreshFailed = false;
  Object? error;
  List<Map<String, dynamic>>? recoveryResult;

  Widget _tile(Map<String, dynamic> r) => ListTile(
    title: Text(recordName(r)),
    subtitle: SelectableText('${statusLabel(r['state'])}\n${r['transaction_id']}'),
  );

  Future<void> recover() async {
    setState(() { busy = true; error = null; refreshFailed = false; });
    try {
      await widget.model.loadTransactions();
      if (!mounted) return;
      final all = widget.model.transactions, pending = all.where(needsRecovery).toList();
      final confirmed = await confirmDialog(
        context,
        title: '整理中断记录',
        confirmLabel: '整理中断记录',
        content: SizedBox(
          width: 600,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text('这是全局操作，可能处理其它游戏的中断解压记录。这里只整理中断状态，不会恢复或删除游戏文件；历史安装记录保持只读。'),
                for (final r in pending) _tile(r),
                if (pending.isEmpty) const Text('当前未发现可见的未完成操作。'),
                ExpansionTile(title: const Text('全部全局记录（核心检查范围）'), children: [for (final r in all) _tile(r)]),
              ],
            ),
          ),
        ),
      );
      if (!confirmed) return;
      late List<Map<String, dynamic>> result;
      try {
        result = (await widget.model.client.call('recover') as List).cast<Map<String, dynamic>>();
      } finally {
        await widget.model.refreshInstallation(widget.model.snapshot?.rows.map((r) => r.id).toSet() ?? {});
      }
      if (mounted) {
        setState(() {
          recoveryResult = result;
          refreshFailed = widget.model.stateRefreshError != null || widget.model.transactionError != null;
        });
      }
    } catch (f) {
      if (mounted) setState(() => error = f);
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  String recordName(Map<String, dynamic> r) {
    final row = widget.model.snapshot?.rows.where((row) => row.id == r['instance_id']).firstOrNull;
    final patch = row?.patches
        .where((p) => p['selection_id'] != null ? p['selection_id'] == r['selection_id'] : p['release_id'] == r['release_id'])
        .firstOrNull;
    return '${row?.name ?? r['instance_id']} · ${patch?['name'] ?? r['release_id']}';
  }

  @override
  Widget build(BuildContext context) {
    final records = widget.model.transactions.where((r) => r['instance_id'] == widget.row.id).toList();
    if (widget.selectedTransactionId case final id?) {
      final index = records.indexWhere((r) => r['transaction_id'] == id);
      if (index > 0) records.insert(0, records.removeAt(index));
    }
    final pending = widget.model.transactions.where(needsRecovery).toList();
    return ListView(
      key: PageStorageKey('${widget.row.id}:records'),
      padding: const EdgeInsets.all(20),
      children: [
        if (widget.model.transactionError != null) SelectableText('操作记录读取失败：${widget.model.transactionError}'),
        if (pending.isNotEmpty)
          paddedCard(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('全局有 ${pending.length} 项中断记录；整理记录不会恢复或删除游戏文件。'),
                OutlinedButton(
                  onPressed: busy || widget.model.tasks.installation?.running == true ? null : recover,
                  child: Text(busy ? '正在整理中断记录' : '整理中断记录'),
                ),
              ],
            ),
          ),
        if (busy) const LinearProgressIndicator(),
        if (error != null) SelectableText('整理失败：$error'),
        if (recoveryResult != null) ...[
          Text(recoveryResult!.isEmpty ? '核心未发现需要处理的操作' : '记录整理已返回 ${recoveryResult!.length} 项实际结果'),
          for (final r in recoveryResult!)
            ListTile(
              title: Text(recordName(r)),
              subtitle: SelectableText('${statusLabel(r['state'])}${r['error'] == null ? '' : '\n${r['error']}'}'),
            ),
          if (refreshFailed) const Text('记录整理结果已返回，状态刷新失败；请重新扫描确认。'),
        ],
        if (records.isEmpty) const Text('当前游戏暂无操作记录'),
        for (final r in records)
          Card(
            child: ExpansionTile(
              key: PageStorageKey('record:${r['transaction_id']}'),
              initiallyExpanded: r['transaction_id'] == widget.selectedTransactionId,
              title: Text(recordName(r)),
              subtitle: Text('${statusLabel(r['state'])} · ${sourceTime(r['updated_at'])}${r['direct'] == true ? '' : ' · 历史记录（只读）'}'),
              children: [
                Padding(
                  padding: const EdgeInsets.all(16),
                  child: SelectionArea(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (r['error'] != null) Text('具体原因：${r['error']}'),
                        Text('事务：${r['transaction_id']}\n计划：${r['plan_id']}\n发行：${r['release_id']}\n选择：${r['selection_id'] ?? '无'}\n创建：${sourceTime(r['created_at'])}'),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
      ],
    );
  }
}
