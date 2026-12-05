part of 'patch_management_page.dart';

class _PatchActionPanel extends StatelessWidget {
  const _PatchActionPanel({
    required this.inset,
    required this.patch,
    required this.busy,
    required this.ready,
    required this.installFocus,
    required this.openDirectory,
    required this.install,
  });
  final double inset;
  final Map<String, dynamic>? patch;
  final bool busy;
  final bool ready;
  final FocusNode installFocus;
  final VoidCallback openDirectory;
  final VoidCallback install;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final patch = this.patch;
    return Padding(
      padding: EdgeInsets.fromLTRB(inset, 8, inset, 20),
      child: Container(
        key: const ValueKey('patch-floating-actions'),
        padding: EdgeInsets.symmetric(horizontal: inset, vertical: 20),
        decoration: BoxDecoration(
          color: scheme.surface,
          borderRadius: BorderRadius.circular(16),
          border: Border.all(color: scheme.outlineVariant),
          boxShadow: [
            BoxShadow(
              color: Colors.black.withValues(alpha: .16),
              blurRadius: 24,
              offset: const Offset(0, 6),
            ),
          ],
        ),
        child: LayoutBuilder(
          builder: (context, footer) {
            final notice = Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  Icons.info_outline,
                  color: scheme.brightness == Brightness.dark
                      ? const Color(0xffffc75b)
                      : const Color(0xff875d00),
                  size: 20,
                ),
                const SizedBox(width: 10),
                const Flexible(
                  child: Text(
                    '安装时请关闭游戏并暂停 Steam 更新',
                    style: TextStyle(fontSize: 13),
                  ),
                ),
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
                  label: const Text('打开游戏目录'),
                ),
                FilledButton.icon(
                  focusNode: installFocus,
                  onPressed: !busy && ready ? install : null,
                  icon: const Icon(Icons.download_outlined, size: 20),
                  label: Text(
                    patch == null
                        ? '下载并安装'
                        : patch['actions']['primary']['label'] == 'overwrite'
                        ? '覆盖安装补丁'
                        : '安装补丁',
                  ),
                ),
              ],
            );
            final textScale = MediaQuery.textScalerOf(context).scale(14) / 14;
            if (footer.maxWidth < 720 * textScale) {
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [notice, const SizedBox(height: 12), buttons],
              );
            }
            return Row(
              children: [
                Expanded(child: notice),
                const SizedBox(width: 16),
                buttons,
              ],
            );
          },
        ),
      ),
    );
  }
}
