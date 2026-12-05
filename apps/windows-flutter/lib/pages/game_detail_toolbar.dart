part of 'library_page.dart';

class _GameDetailToolbar extends StatelessWidget {
  const _GameDetailToolbar({
    required this.row,
    required this.model,
    required this.tab,
    required this.onTabChanged,
  });
  final GameRow row;
  final AppModel model;
  final int tab;
  final ValueChanged<int> onTabChanged;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final running = model.queryRunning(row);
    final textScale = MediaQuery.textScalerOf(context).scale(14) / 14;
    final navigation = SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: SegmentedButton<int>(
        showSelectedIcon: false,
        style: SegmentedButton.styleFrom(
          selectedBackgroundColor: scheme.primaryContainer,
          selectedForegroundColor: scheme.onPrimaryContainer,
          side: BorderSide(color: scheme.outlineVariant),
          visualDensity: VisualDensity.compact,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(12),
          ),
        ),
        segments: const [
          ButtonSegment(
            value: 0,
            icon: Icon(Icons.build_outlined, size: 18),
            label: Text('补丁管理'),
          ),
          ButtonSegment(
            value: 1,
            icon: Icon(Icons.receipt_long_outlined, size: 18),
            label: Text('操作记录'),
          ),
          ButtonSegment(
            value: 2,
            icon: Icon(Icons.bookmark_outline, size: 18),
            label: Text('游戏订阅'),
          ),
        ],
        selected: {tab},
        onSelectionChanged: (value) => onTabChanged(value.single),
      ),
    );
    final rematch = Visibility(
      visible: tab == 0,
      maintainSize: true,
      maintainState: true,
      maintainAnimation: true,
      child: SizedBox(
        width: 144 * textScale,
        child: OutlinedButton.icon(
          key: const ValueKey('game-rematch'),
          onPressed: running ? null : () => model.rematch(row),
          icon: running
              ? const SizedBox(
                  width: 18,
                  height: 18,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              : const Icon(Icons.refresh, size: 18),
          label: Text(running ? '正在匹配' : '重新匹配'),
        ),
      ),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        if (constraints.maxWidth < 560 * textScale) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              navigation,
              const SizedBox(height: 8),
              Align(alignment: Alignment.centerRight, child: rematch),
            ],
          );
        }
        return Row(
          children: [
            Expanded(child: navigation),
            const SizedBox(width: 16),
            rematch,
          ],
        );
      },
    );
  }
}
