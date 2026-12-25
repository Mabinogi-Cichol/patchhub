import 'package:flutter/material.dart';

import '../i18n/app_i18n.dart';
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
        title: tr('windows.records.finalize'),
        confirmLabel: tr('windows.records.finalize'),
        content: SizedBox(
          width: 600,
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(tr('windows.records.globalWarning')),
                for (final r in pending) _tile(r),
                if (pending.isEmpty) Text(tr('windows.records.noPending')),
                ExpansionTile(title: Text(tr('windows.records.allGlobal')), children: [for (final r in all) _tile(r)]),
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
    Localizations.localeOf(context);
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
        if (widget.model.transactionError != null) SelectableText(tr('windows.records.readFailed', {'error': widget.model.transactionError})),
        if (pending.isNotEmpty)
          paddedCard(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(tr('windows.records.pendingCount', {'count': pending.length})),
                OutlinedButton(
                  onPressed: busy || widget.model.tasks.installation?.running == true ? null : recover,
                  child: Text(tr(busy ? 'windows.records.finalizing' : 'windows.records.finalize')),
                ),
              ],
            ),
          ),
        if (busy) const LinearProgressIndicator(),
        if (error != null) SelectableText(tr('windows.records.finalizeFailed', {'error': error})),
        if (recoveryResult != null) ...[
          Text(recoveryResult!.isEmpty ? tr('windows.records.noResults') : tr('windows.records.resultCount', {'count': recoveryResult!.length})),
          for (final r in recoveryResult!)
            ListTile(
              title: Text(recordName(r)),
              subtitle: SelectableText('${statusLabel(r['state'])}${r['error'] == null ? '' : '\n${r['error']}'}'),
            ),
          if (refreshFailed) Text(tr('windows.records.refreshFailed')),
        ],
        if (records.isEmpty) Text(tr('windows.records.empty')),
        for (final r in records)
          Card(
            child: ExpansionTile(
              key: PageStorageKey('record:${r['transaction_id']}'),
              initiallyExpanded: r['transaction_id'] == widget.selectedTransactionId,
              title: Text(recordName(r)),
              subtitle: Text('${statusLabel(r['state'])} · ${sourceTime(r['updated_at'])}${r['direct'] == true ? '' : ' · ${tr('windows.records.historyReadonly')}'}'),
              children: [
                Padding(
                  padding: const EdgeInsets.all(16),
                  child: SelectionArea(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        if (r['error'] != null) Text(tr('windows.records.reason', {'error': r['error']})),
                        Text(tr('windows.records.details', {'transaction': r['transaction_id'], 'plan': r['plan_id'], 'release': r['release_id'], 'selection': r['selection_id'] ?? tr('windows.records.none'), 'created': sourceTime(r['created_at'])})),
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
