import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../i18n/app_i18n.dart';
import 'common_ui.dart';

class ScriptSourceEditor extends StatefulWidget {
  const ScriptSourceEditor({super.key, this.document, this.readOnly = false, this.onLoadPrompt, required this.onSave});
  final Map<String, dynamic>? document;
  final bool readOnly;
  final Future<String> Function()? onLoadPrompt;
  final Future<void> Function(Map<String, Object?> params) onSave;
  @override
  State<ScriptSourceEditor> createState() => _ScriptSourceEditorState();
}

class _ScriptSourceEditorState extends State<ScriptSourceEditor> {
  late final Map<String, dynamic> original = widget.document?['rule'] as Map<String, dynamic>? ?? {};
  late final codeController = TextEditingController(text: widget.document?['code'] as String? ?? '');
  bool saving = false, loadingPrompt = false, copiedCode = false, copiedPrompt = false;
  String? error;

  String? get target => (widget.document?['source_id'] ?? original['id']) as String?;
  String get displayName => (widget.document?['name'] ?? target ?? '').toString();
  String get roleLabel => original['role'] == 'fallback_indexer' ? tr('windows.sourceEditor.fallback') : tr('windows.sourceEditor.index');
  String hostList(String k) {
    final v = (original[k] as List<dynamic>? ?? const []).map((i) => i.toString()).where((i) => i.isNotEmpty).toList();
    return v.isEmpty ? tr('windows.sourceEditor.none') : v.join(' · ');
  }

  @override
  void dispose() {
    codeController.dispose();
    super.dispose();
  }

  Future<void> copyPrompt() async {
    final loader = widget.onLoadPrompt;
    if (loader == null) return;
    setState(() { loadingPrompt = true; error = null; copiedPrompt = false; });
    try {
      await Clipboard.setData(ClipboardData(text: await loader()));
      if (mounted) setState(() => copiedPrompt = true);
    } catch (f) {
      if (mounted) setState(() => error = tr('windows.sourceEditor.copyPromptFailed', {'error': f}));
    } finally {
      if (mounted) setState(() => loadingPrompt = false);
    }
  }

  Future<void> save() async {
    setState(() { saving = true; error = null; copiedPrompt = false; });
    try {
      await widget.onSave({'source_id': ?target, 'api_version': widget.document?['api_version'] ?? 1, 'code': codeController.text});
      if (mounted) Navigator.of(context).pop(true);
    } catch (f) {
      if (mounted) setState(() => error = '$f');
    } finally {
      if (mounted) setState(() => saving = false);
    }
  }

  Future<void> copyCode() async {
    try {
      await Clipboard.setData(ClipboardData(text: codeController.text));
      if (mounted) setState(() => copiedCode = true);
    } catch (f) {
      if (mounted) setState(() => error = tr('windows.sourceEditor.copyFailed', {'error': f}));
    }
  }

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final isCreate = target == null && !widget.readOnly;
    final scheme = Theme.of(context).colorScheme;
    return PopScope(
      canPop: !saving,
      child: AlertDialog(
        title: Text(widget.readOnly ? tr('windows.sourceEditor.viewNamed', {'source': target}) : target == null ? tr('windows.sourceEditor.importScript') : tr('windows.sourceEditor.editNamed', {'source': target})),
        content: SizedBox(
          width: 760,
          child: SingleChildScrollView(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Text(widget.readOnly
                    ? tr('windows.sourceEditor.builtInReadOnly')
                    : isCreate
                    ? tr('windows.sourceEditor.importNotice')
                    : tr('windows.sourceEditor.editNotice')),
                const SizedBox(height: 12),
                if (isCreate && widget.onLoadPrompt != null) ...[
                  Align(
                    alignment: Alignment.centerLeft,
                    child: OutlinedButton.icon(
                      key: const ValueKey('script-copy-prompt'),
                      onPressed: saving || loadingPrompt ? null : copyPrompt,
                      icon: const Icon(Icons.copy_all, size: 18),
                      label: Text(loadingPrompt ? tr('windows.sourceEditor.loadingPrompt') : tr('windows.sourceEditor.copyPrompt')),
                    ),
                  ),
                  if (copiedPrompt) ...[const SizedBox(height: 6), Text(tr('windows.sourceEditor.promptCopied'))],
                  const SizedBox(height: 12),
                ],
                if (target != null)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 12),
                    child: borderedBox(
                      context,
                      padding: const EdgeInsets.all(12),
                      radius: 8,
                      child: SelectableText(
                        tr('windows.sourceEditor.metadata', {'id': target, 'name': displayName, 'role': roleLabel, 'pageHosts': hostList('page_hosts'), 'downloadHosts': hostList('download_hosts')}),
                        key: const ValueKey('script-summary'),
                      ),
                    ),
                  ),
                TextField(
                  key: const ValueKey('script-code'),
                  controller: codeController,
                  enabled: !saving && !widget.readOnly,
                  readOnly: saving || widget.readOnly,
                  minLines: 12,
                  maxLines: 20,
                  style: const TextStyle(fontFamily: 'monospace'),
                  decoration: InputDecoration(
                    labelText: tr('windows.sourceEditor.luaSource'),
                    hintText: isCreate ? tr('windows.sourceEditor.luaHint') : null,
                    border: const OutlineInputBorder(),
                  ),
                ),
                if (error != null) ...[const SizedBox(height: 10), SelectableText(error!, style: TextStyle(color: scheme.error))],
                if (copiedCode) ...[const SizedBox(height: 8), Text(tr('windows.sourceEditor.codeCopied'))],
              ],
            ),
          ),
        ),
        actions: [
          if (widget.readOnly) TextButton(onPressed: copyCode, child: Text(tr('windows.sourceEditor.copyCode'))),
          TextButton(onPressed: saving ? null : () => Navigator.of(context).pop(), child: Text(widget.readOnly ? tr('windows.sourceEditor.close') : tr('windows.sourceEditor.cancel'))),
          if (!widget.readOnly)
            FilledButton(
              onPressed: saving ? null : save,
              child: Text(saving ? tr('windows.sourceEditor.saving') : target == null ? tr('windows.sourceEditor.saveImport') : tr('windows.sourceEditor.saveReplace', {'source': target})),
            ),
        ],
      ),
    );
  }
}
