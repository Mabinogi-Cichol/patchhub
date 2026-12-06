part of 'library_page.dart';

class _LibraryOverview extends StatefulWidget {
  const _LibraryOverview({
    super.key,
    required this.model,
    required this.rows,
    required this.visible,
    required this.filter,
    required this.filterCounts,
    required this.search,
    required this.scroll,
    required this.artwork,
    required this.hiddenCoverId,
    required this.onSearchChanged,
    required this.onFilterChanged,
    required this.onOpenGame,
  });

  final AppModel model;
  final List<GameRow> rows;
  final List<GameRow> visible;
  final GameFilter filter;
  final Map<GameFilter, int> filterCounts;
  final TextEditingController search;
  final ScrollController scroll;
  final SteamArtworkStore artwork;
  final String? hiddenCoverId;
  final ValueChanged<String> onSearchChanged;
  final ValueChanged<GameFilter> onFilterChanged;
  final ValueChanged<GameRow> onOpenGame;

  @override
  State<_LibraryOverview> createState() => _LibraryOverviewState();
}

class _LibraryOverviewState extends State<_LibraryOverview> {
  static const columnGap = 16.0;
  static const rowGap = 20.0;
  static const gridTop = 8.0;
  final searchFocus = FocusNode(debugLabel: 'library search');
  final posters = <String, _LibraryPosterState>{};
  late int columns;
  late double tileHeight;

  @override
  void dispose() {
    searchFocus.dispose();
    super.dispose();
  }

  bool restorePosition(String id, {double? savedOffset}) {
    if (!widget.scroll.hasClients) return false;
    final position = widget.scroll.position;
    final index = widget.visible.indexWhere((row) => row.id == id);
    final double offset;
    if (index == -1) {
      offset = 0;
    } else {
      final top = gridTop + (index ~/ columns) * (tileHeight + rowGap);
      final bottom = top + tileHeight;
      final current = savedOffset ?? position.pixels;
      final end = current + position.viewportDimension;
      if (savedOffset != null && bottom > current && top < end) {
        offset = current;
      } else if (top < current || tileHeight > position.viewportDimension) {
        offset = top;
      } else if (bottom > end) {
        offset = bottom - position.viewportDimension;
      } else {
        offset = current;
      }
    }
    final target = offset.clamp(0.0, position.maxScrollExtent);
    if (position.pixels == target) return false;
    position.jumpTo(target);
    return true;
  }

  void focusEntry(String id) =>
      (posters[id]?.focus ?? searchFocus).requestFocus();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final scanning = widget.model.scanning;
    final appCounts = <int, int>{};
    for (final row in widget.rows) {
      final appId = row.game['appid'] as int;
      appCounts.update(appId, (count) => count + 1, ifAbsent: () => 1);
    }
    final scanButton = OutlinedButton.icon(
      onPressed: scanning ? null : widget.model.refresh,
      icon: scanning
          ? const SizedBox.square(
              dimension: 16,
              child: CircularProgressIndicator(strokeWidth: 2),
            )
          : const Icon(Icons.refresh, size: 18),
      label: Text(scanning ? '正在扫描' : '重新扫描游戏库'),
    );
    final hasSnapshot = widget.model.snapshot != null;
    final noMatches = widget.rows.isNotEmpty;
    final textScaler = MediaQuery.textScalerOf(context);
    return LayoutBuilder(
      builder: (context, constraints) {
        final gutter = constraints.maxWidth < 650 ? 16.0 : 32.0;
        final innerWidth = constraints.maxWidth - 2 * gutter;
        final heading = Semantics(
          header: true,
          child: Text(
            '游戏库',
            style: theme.textTheme.headlineSmall?.copyWith(
              fontWeight: FontWeight.w700,
            ),
          ),
        );
        final actions = Wrap(
          spacing: 12,
          runSpacing: 8,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            SizedBox(
              width: innerWidth.clamp(0, 250).toDouble(),
              child: TextField(
                focusNode: searchFocus,
                controller: widget.search,
                decoration: const InputDecoration(
                  hintText: '搜索名称或 AppID',
                  prefixIcon: Icon(Icons.search, size: 20),
                ),
                onChanged: widget.onSearchChanged,
              ),
            ),
            scanButton,
          ],
        );
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ConstrainedBox(
              constraints: BoxConstraints(
                maxHeight: constraints.maxHeight * .6,
              ),
              child: SingleChildScrollView(
                padding: EdgeInsets.fromLTRB(gutter, 20, gutter, 8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (innerWidth >= 520 + textScaler.scale(100))
                      Row(
                        mainAxisAlignment: MainAxisAlignment.spaceBetween,
                        children: [heading, actions],
                      )
                    else ...[
                      heading,
                      const SizedBox(height: 12),
                      actions,
                    ],
                    const SizedBox(height: 12),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        for (final filter in GameFilter.values)
                          ChoiceChip(
                            key: ValueKey(filter),
                            selected: widget.filter == filter,
                            showCheckmark: false,
                            avatarBoxConstraints: const BoxConstraints.tightFor(
                              width: 18,
                              height: 18,
                            ),
                            labelPadding: const EdgeInsets.only(
                              left: 6,
                              right: 4,
                            ),
                            avatar: Icon(
                              filter.icon,
                              size: 18,
                              color: widget.filter == filter
                                  ? scheme.onPrimaryContainer
                                  : scheme.onSurfaceVariant,
                            ),
                            label: Text(
                              '${filter.label}  ${widget.filterCounts[filter]!}',
                            ),
                            onSelected: (_) => widget.onFilterChanged(filter),
                            side: BorderSide(
                              color: widget.filter == filter
                                  ? scheme.secondary
                                  : scheme.outlineVariant,
                            ),
                          ),
                      ],
                    ),
                  ],
                ),
              ),
            ),
            Expanded(
              child: widget.visible.isEmpty
                  ? Center(
                      child: SingleChildScrollView(
                        padding: const EdgeInsets.all(16),
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Icon(
                              Icons.videogame_asset_off_outlined,
                              size: 36,
                              color: scheme.onSurfaceVariant,
                            ),
                            const SizedBox(height: 12),
                            Text(
                              noMatches
                                  ? '没有符合条件的游戏'
                                  : hasSnapshot
                                  ? '未发现已安装游戏'
                                  : scanning
                                  ? '正在扫描游戏库'
                                  : widget.model.error != null
                                  ? '游戏库暂不可用'
                                  : '尚未扫描',
                              style: theme.textTheme.titleMedium,
                            ),
                            if (noMatches && widget.search.text.isNotEmpty)
                              TextButton(
                                onPressed: () {
                                  widget.search.clear();
                                  widget.onSearchChanged('');
                                  searchFocus.requestFocus();
                                },
                                child: const Text('清除搜索'),
                              ),
                            if (noMatches && widget.filter != GameFilter.all)
                              TextButton(
                                onPressed: () =>
                                    widget.onFilterChanged(GameFilter.all),
                                child: const Text('查看全部游戏'),
                              ),
                          ],
                        ),
                      ),
                    )
                  : LayoutBuilder(
                      builder: (context, grid) {
                        columns = math.max(
                          1,
                          ((innerWidth + columnGap) / (158 + columnGap))
                              .floor(),
                        );
                        final tileWidth =
                            (innerWidth - (columns - 1) * columnGap) / columns;
                        final coverHeight = tileWidth * 1.5;
                        final titleHeight = (textScaler.scale(14) * 2.7)
                            .ceilToDouble();
                        final reservePath = appCounts.values.any(
                          (count) => count > 1,
                        );
                        tileHeight =
                            coverHeight +
                            titleHeight +
                            26 +
                            textScaler.scale(reservePath ? 50 : 34);
                        return GridView.builder(
                          key: const PageStorageKey('library-poster-grid'),
                          controller: widget.scroll,
                          padding: EdgeInsets.fromLTRB(
                            gutter,
                            gridTop,
                            gutter,
                            24,
                          ),
                          gridDelegate:
                              SliverGridDelegateWithFixedCrossAxisCount(
                                crossAxisCount: columns,
                                crossAxisSpacing: columnGap,
                                mainAxisSpacing: rowGap,
                                mainAxisExtent: tileHeight,
                              ),
                          itemCount: widget.visible.length,
                          itemBuilder: (context, index) {
                            final row = widget.visible[index];
                            final id = row.game['appid'] as int;
                            return _LibraryPoster(
                              key: ValueKey(row.id),
                              row: row,
                              height: coverHeight,
                              titleHeight: titleHeight,
                              artwork: widget.artwork.load(id),
                              querying: widget.model.queryRunning(row),
                              multiple: appCounts[id]! > 1,
                              hideCover: widget.hiddenCoverId == row.id,
                              posters: posters,
                              onOpen: () => widget.onOpenGame(row),
                            );
                          },
                        );
                      },
                    ),
            ),
          ],
        );
      },
    );
  }
}

class _LibraryPoster extends StatefulWidget {
  const _LibraryPoster({
    super.key,
    required this.row,
    required this.height,
    required this.titleHeight,
    required this.artwork,
    required this.querying,
    required this.multiple,
    required this.hideCover,
    required this.posters,
    required this.onOpen,
  });

  final GameRow row;
  final double height;
  final double titleHeight;
  final Future<SteamArtwork> artwork;
  final bool querying;
  final bool multiple;
  final bool hideCover;
  final Map<String, _LibraryPosterState> posters;
  final VoidCallback onOpen;

  @override
  State<_LibraryPoster> createState() => _LibraryPosterState();
}

class _LibraryPosterState extends State<_LibraryPoster> {
  final coverKey = GlobalKey();
  final focus = FocusNode(debugLabel: 'library poster');
  bool focused = false;

  @override
  void initState() {
    super.initState();
    widget.posters[widget.row.id] = this;
  }

  @override
  void dispose() {
    if (widget.posters[widget.row.id] == this) {
      widget.posters.remove(widget.row.id);
    }
    focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final shape = RoundedRectangleBorder(
      borderRadius: BorderRadius.circular(9),
      side: BorderSide(
        color: focused ? scheme.secondary : scheme.outlineVariant,
        width: focused ? 2 : 1,
      ),
    );
    final path = widget.multiple
        ? displayGamePath(widget.row.game['library_path'] as String)
        : null;
    return Material(
      color: scheme.surface,
      shape: shape,
      clipBehavior: Clip.antiAlias,
      borderOnForeground: true,
      child: Semantics(
        button: true,
        child: InkWell(
          focusNode: focus,
          onFocusChange: (value) => setState(() => focused = value),
          onTap: widget.onOpen,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ClipRRect(
                key: coverKey,
                borderRadius: const BorderRadius.vertical(
                  top: Radius.circular(8),
                ),
                child: SizedBox(
                  height: widget.height,
                  child: Opacity(
                    opacity: widget.hideCover ? 0 : 1,
                    child: GameArtwork(
                      artwork: widget.artwork,
                      kind: ArtworkKind.cover,
                    ),
                  ),
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(10, 8, 10, 0),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SizedBox(
                      height: widget.titleHeight,
                      child: Text(
                        widget.row.name,
                        maxLines: 2,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          fontSize: 14,
                          height: 1.35,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    const SizedBox(height: 4),
                    GameStatus(row: widget.row, querying: widget.querying),
                    if (path != null)
                      Tooltip(
                        message: path,
                        excludeFromSemantics: true,
                        child: Text(
                          path,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 12,
                            color: scheme.onSurfaceVariant,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
