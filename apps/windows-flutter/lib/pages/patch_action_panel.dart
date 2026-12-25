part of 'patch_management_page.dart';

class _PatchActionPanel extends StatelessWidget {
  const _PatchActionPanel({
    required this.inset,
    required this.installLabel,
    required this.busy,
    required this.ready,
    required this.installFocus,
    required this.openDirectory,
    required this.install,
  });
  final double inset;
  final String installLabel;
  final bool busy, ready;
  final FocusNode installFocus;
  final VoidCallback openDirectory, install;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Padding(
      padding: EdgeInsets.fromLTRB(inset, 8, inset, 20),
      child: Container(
        key: const ValueKey('patch-floating-actions'),
        padding: EdgeInsets.symmetric(horizontal: inset, vertical: 20),
        decoration: BoxDecoration(
          color: scheme.surface,
          borderRadius: BorderRadius.circular(16),
          border: Border.all(color: scheme.outlineVariant),
          boxShadow: [BoxShadow(color: Colors.black.withValues(alpha: .16), blurRadius: 24, offset: const Offset(0, 6))],
        ),
        child: LayoutBuilder(
          builder: (ctx, footer) {
            final notice = Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  Icons.info_outline,
                  color: scheme.brightness == Brightness.dark ? const Color(0xffffc75b) : const Color(0xff875d00),
                  size: 20,
                ),
                const SizedBox(width: 10),
                Flexible(child: Text(tr('windows.patch.closeGameNotice'), style: const TextStyle(fontSize: 13))),
              ],
            );
            final buttons = Wrap(
              alignment: WrapAlignment.end,
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                OutlinedButton.icon(
                  onPressed: openDirectory,
                  icon: const Icon(Icons.folder_open_outlined, size: 18),
                  label: Text(tr('windows.patch.openDirectory')),
                ),
                FilledButton.icon(
                  focusNode: installFocus,
                  onPressed: !busy && ready ? install : null,
                  icon: const Icon(Icons.download_outlined, size: 20),
                  label: Text(installLabel),
                ),
              ],
            );
            final textScale = MediaQuery.textScalerOf(ctx).scale(14) / 14;
            return footer.maxWidth < 720 * textScale
                ? Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [notice, const SizedBox(height: 12), buttons])
                : Row(children: [Expanded(child: notice), const SizedBox(width: 16), buttons]);
          },
        ),
      ),
    );
  }
}
