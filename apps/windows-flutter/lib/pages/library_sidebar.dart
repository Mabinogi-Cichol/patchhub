part of 'library_page.dart';

class _LibrarySidebar extends StatelessWidget {
  const _LibrarySidebar({
    required this.width,
    required this.model,
    required this.rows,
    required this.visible,
    required this.filter,
    required this.search,
    required this.backFocus,
    required this.selectedId,
    required this.scroll,
    required this.artwork,
    required this.onQueryChanged,
    required this.onFilterChanged,
    required this.onSelectGame,
    required this.onReturnToOverview,
  });
  final double width;
  final AppModel model;
  final List<GameRow> rows;
  final List<GameRow> visible;
  final GameFilter filter;
  final TextEditingController search;
  final FocusNode backFocus;
  final String selectedId;
  final ScrollController scroll;
  final SteamArtworkStore artwork;
  final ValueChanged<String> onQueryChanged;
  final ValueChanged<GameFilter> onFilterChanged;
  final ValueChanged<GameRow> onSelectGame;
  final VoidCallback onReturnToOverview;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return SizedBox(
      width: width < 1050
          ? 228
          : width >= 1440
          ? 296
          : 272,
      child: ColoredBox(
        color: scheme.surface,
        child: LayoutBuilder(
          builder: (context, sidebar) => Column(
            children: [
              Align(
                alignment: Alignment.centerLeft,
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
                  child: TextButton.icon(
                    focusNode: backFocus,
                    onPressed: onReturnToOverview,
                    icon: const Icon(Icons.arrow_back, size: 18),
                    label: const Text('返回游戏库'),
                  ),
                ),
              ),
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxHeight: sidebar.maxHeight * 0.65,
                ),
                child: SingleChildScrollView(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Padding(
                        padding: const EdgeInsets.fromLTRB(16, 4, 16, 16),
                        child: TextField(
                          controller: search,
                          decoration: const InputDecoration(
                            hintText: '搜索名称或 AppID',
                            prefixIcon: Icon(Icons.search, size: 20),
                          ),
                          onChanged: onQueryChanged,
                        ),
                      ),
                      for (final value in [
                        GameFilter.matched,
                        GameFilter.installed,
                        GameFilter.all,
                        GameFilter.attention,
                      ])
                        Padding(
                          padding: const EdgeInsets.fromLTRB(12, 0, 12, 4),
                          child: Material(
                            color: filter == value
                                ? scheme.primaryContainer
                                : Colors.transparent,
                            borderRadius: BorderRadius.circular(10),
                            child: InkWell(
                              borderRadius: BorderRadius.circular(10),
                              onTap: () => onFilterChanged(value),
                              child: Padding(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 12,
                                  vertical: 8,
                                ),
                                child: Row(
                                  children: [
                                    Icon(
                                      switch (value) {
                                        GameFilter.matched =>
                                          Icons.science_outlined,
                                        GameFilter.installed => Icons.task_alt,
                                        GameFilter.all =>
                                          Icons.grid_view_rounded,
                                        GameFilter.attention =>
                                          Icons.error_outline,
                                      },
                                      size: 18,
                                      color: filter == value
                                          ? scheme.onPrimaryContainer
                                          : scheme.onSurfaceVariant,
                                    ),
                                    const SizedBox(width: 10),
                                    Expanded(
                                      child: Text(
                                        value.label,
                                        style: TextStyle(
                                          fontSize: 14,
                                          fontWeight: filter == value
                                              ? FontWeight.w600
                                              : FontWeight.w400,
                                        ),
                                      ),
                                    ),
                                    const SizedBox(width: 4),
                                    Text(
                                      '${filterGames(rows, value, search.text).length}',
                                      style: TextStyle(
                                        fontSize: 12,
                                        color: scheme.onSurfaceVariant,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                            ),
                          ),
                        ),
                      const SizedBox(height: 8),
                    ],
                  ),
                ),
              ),
              if (model.scanning) const LinearProgressIndicator(minHeight: 2),
              Expanded(
                child: visible.isEmpty
                    ? SingleChildScrollView(
                        child: Padding(
                          padding: const EdgeInsets.all(16),
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              const Icon(
                                Icons.videogame_asset_off_outlined,
                                size: 32,
                              ),
                              const SizedBox(height: 12),
                              Text(
                                model.snapshot == null
                                    ? (model.scanning ? '正在扫描游戏库' : '尚未扫描')
                                    : rows.isEmpty
                                    ? '未发现已安装游戏'
                                    : '没有符合条件的游戏',
                              ),
                              if (filter != GameFilter.all && rows.isNotEmpty)
                                TextButton(
                                  onPressed: () =>
                                      onFilterChanged(GameFilter.all),
                                  child: const Text('查看全部游戏'),
                                ),
                            ],
                          ),
                        ),
                      )
                    : ListView.builder(
                        key: const PageStorageKey('library-sidebar-list'),
                        controller: scroll,
                        padding: const EdgeInsets.symmetric(horizontal: 10),
                        itemCount: visible.length,
                        itemBuilder: (context, index) {
                          final item = visible[index];
                          final multiple =
                              rows
                                  .where(
                                    (r) =>
                                        r.game['appid'] == item.game['appid'],
                                  )
                                  .length >
                              1;
                          final selected = selectedId == item.id;
                          return Padding(
                            padding: const EdgeInsets.only(bottom: 4),
                            child: Material(
                              color: selected
                                  ? scheme.primaryContainer.withValues(
                                      alpha: 0.65,
                                    )
                                  : Colors.transparent,
                              shape: RoundedRectangleBorder(
                                borderRadius: BorderRadius.circular(12),
                                side: BorderSide(
                                  color: selected
                                      ? scheme.secondary
                                      : Colors.transparent,
                                ),
                              ),
                              clipBehavior: Clip.antiAlias,
                              child: InkWell(
                                onTap: () => onSelectGame(item),
                                child: Padding(
                                  padding: const EdgeInsets.all(8),
                                  child: Row(
                                    children: [
                                      ClipRRect(
                                        borderRadius: BorderRadius.circular(8),
                                        child: SizedBox(
                                          width: 48,
                                          height: 54,
                                          child: GameArtwork(
                                            artwork: artwork.load(
                                              item.game['appid'] as int,
                                            ),
                                          ),
                                        ),
                                      ),
                                      const SizedBox(width: 10),
                                      Expanded(
                                        child: Column(
                                          crossAxisAlignment:
                                              CrossAxisAlignment.start,
                                          children: [
                                            Text(
                                              item.name,
                                              maxLines: 2,
                                              overflow: TextOverflow.ellipsis,
                                              style: TextStyle(
                                                fontSize: 14,
                                                fontWeight: selected
                                                    ? FontWeight.w600
                                                    : FontWeight.w400,
                                              ),
                                            ),
                                            const SizedBox(height: 4),
                                            GameStatus(
                                              row: item,
                                              querying: model.queryRunning(
                                                item,
                                              ),
                                            ),
                                            if (multiple)
                                              Text(
                                                displayGamePath(
                                                  item.game['library_path']
                                                      as String,
                                                ),
                                                style: TextStyle(
                                                  fontSize: 12,
                                                  color:
                                                      scheme.onSurfaceVariant,
                                                ),
                                              ),
                                          ],
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                          );
                        },
                      ),
              ),
              Padding(
                padding: const EdgeInsets.all(12),
                child: OutlinedButton.icon(
                  onPressed: model.scanning ? null : model.refresh,
                  icon: const Icon(Icons.refresh, size: 18),
                  label: Text(
                    model.scanning ? '正在扫描' : '重新扫描游戏库',
                    style: const TextStyle(fontSize: 13),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
