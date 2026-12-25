import '../i18n/app_i18n.dart';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';

import '../app.dart';
import '../host/steam_artwork.dart';
import '../models/app_model.dart';
import '../models/library.dart';
import '../presentation/desktop_toolbar.dart';
import '../presentation/game_artwork.dart';
import '../presentation/game_status.dart';
import '../presentation/library_presentation.dart';
import 'common_ui.dart';
import 'patch_management_page.dart';
import 'records_page.dart';
import 'settings_page.dart';
import 'source_pages.dart';

part 'library_sidebar.dart';
part 'library_overview.dart';
part 'library_transition.dart';
part 'game_detail_toolbar.dart';

Widget _themeIcon(ThemeMode mode) => switch (mode) {
  ThemeMode.light => const Icon(Icons.light_mode_outlined, size: 20),
  ThemeMode.dark => const Icon(Icons.dark_mode_outlined, size: 20),
  ThemeMode.system => const SizedBox(
    key: ValueKey('system-theme-icon'),
    width: 20,
    height: 20,
    child: Row(children: [
      ClipRect(child: Align(widthFactor: 0.5, alignment: Alignment.centerLeft, child: Icon(Icons.light_mode_outlined, size: 20))),
      ClipRect(child: Align(widthFactor: 0.5, alignment: Alignment.centerRight, child: Icon(Icons.dark_mode_outlined, size: 20))),
    ]),
  ),
};

class LibraryPage extends StatefulWidget {
  const LibraryPage({super.key, required this.model, this.artwork});
  final AppModel model;
  final SteamArtworkStore? artwork;
  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> with SingleTickerProviderStateMixin {
  GameFilter filter = GameFilter.matched;
  GameRow? selectedRow, _outgoingRow;
  String? selectedKey, mirror, selectionNotice, selectedTransactionId;
  bool settingsOpen = false;
  int tab = 0, _navigation = 0;
  final scroll = ScrollController(), _wallScroll = ScrollController();
  final _search = TextEditingController();
  final _backFocus = FocusNode(debugLabel: 'return to library');
  final _overview = GlobalKey<_LibraryOverviewState>(), _scene = GlobalKey(), _detailCover = GlobalKey();
  late final _motionController = AnimationController(vsync: this)
    ..addStatusListener((s) {
      if (s == AnimationStatus.completed) setState(_finishMotion);
    });
  _LibraryMotion? _motion;
  _CoverFlight? _flight;
  ({String id, GameFilter filter, String query, double offset})? _entry;
  ({Size size, double pixelRatio, bool reduceMotion})? _window;
  late final artwork = widget.artwork ??
      SteamArtworkStore(languageForRoot: (root) => widget.model.snapshot?.steamLanguage(root));
  ScanSnapshot? artworkSnapshot;

  String get query => _search.text;

  @override
  void initState() {
    super.initState();
    widget.model.addListener(changed);
    widget.model.initialize();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final window = (
      size: MediaQuery.sizeOf(context),
      pixelRatio: MediaQuery.devicePixelRatioOf(context),
      reduceMotion: MediaQuery.disableAnimationsOf(context),
    );
    if (_window != window && _motion != null) _finishMotion();
    _window = window;
  }

  @override
  void dispose() {
    widget.model.removeListener(changed);
    _flight?.image.dispose();
    _motionController.dispose();
    _backFocus.dispose();
    _search.dispose();
    _wallScroll.dispose();
    scroll.dispose();
    super.dispose();
  }

  void changed() {
    if (artworkSnapshot != widget.model.snapshot) {
      artworkSnapshot = widget.model.snapshot;
      artwork.refresh();
      if (_motion != null) _finishMotion();
    }
    final row = widget.model.snapshot?.rows.where((r) => r.id == selectedRow?.id).firstOrNull;
    if (row != null) {
      selectedRow = row;
      final entries = displayEntries(row);
      if (selectedKey != null && !entries.any((e) => e.selectionKey == selectedKey)) {
        selectedKey = entries.firstOrNull?.selectionKey;
        mirror = null;
        selectionNotice = 'windows.library.selection_missing';
      }
      final entry = entries.where((e) => e.selectionKey == selectedKey).firstOrNull;
      if (mirror != null && entry != null && !entry.choices.any((p) => patchKey(p) == mirror)) {
        mirror = null;
        selectionNotice = 'windows.library.download_changed';
      }
    }
    if (mounted) setState(() {});
  }

  void _selectGame(GameRow row) {
    selectedRow = row;
    selectedKey = displayEntries(row).firstOrNull?.selectionKey;
    mirror = selectionNotice = null;
    tab = 0;
    settingsOpen = false;
  }

  void selectGame(GameRow row) => setState(() {
    _finishMotion();
    _selectGame(row);
  });

  void _changeTab(int value) => setState(() {
    _finishMotion();
    tab = value;
  });

  void selectEntry(String key) => setState(() {
    _finishMotion();
    if (selectedKey != key) mirror = null;
    selectedKey = key;
    tab = 0;
    selectionNotice = null;
  });

  void _changeQuery(String _) => setState(() {
    _finishMotion();
    _resetActiveScroll();
  });

  void _changeFilter(GameFilter value) {
    if (filter == value) return;
    setState(() {
      _finishMotion();
      filter = value;
      _resetActiveScroll();
    });
  }

  void _resetActiveScroll() {
    final active = selectedRow == null ? _wallScroll : scroll;
    if (active.hasClients) active.jumpTo(0);
  }

  void _toggleSettings() {
    setState(() {
      _navigation++;
      _finishMotion();
      settingsOpen = !settingsOpen;
    });
    if (!settingsOpen && selectedRow != null) {
      final nav = _navigation;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && nav == _navigation && selectedRow != null) _backFocus.requestFocus();
      });
    }
  }

  void _beginMotion(_LibraryMotion motion, _CoverAnchor? source) {
    _motion = motion;
    _motionController.value = 0;
    if (source != null) _flight = _CoverFlight(source.bounds, source.image.clone());
  }

  void _startMotion(_CoverAnchor? target) {
    if (_flight case final flight?) {
      setState(() {
        if (target == null) {
          flight.image.dispose();
          _flight = null;
        } else {
          flight.end = target.bounds;
        }
      });
    }
    _motionController.duration = Duration(milliseconds: _motion == _LibraryMotion.opening ? 320 : 260);
    _motionController.forward();
  }

  void _finishMotion() {
    if (_motion == null) return;
    _motionController.stop();
    _motion = null;
    _outgoingRow = null;
    _flight?.image.dispose();
    _flight = null;
  }

  void openGameFromOverview(GameRow row) {
    final animate = !_window!.reduceMotion && _motion == null;
    final from = animate ? _wallCover(row.id) : null;
    final nav = ++_navigation;
    setState(() {
      _finishMotion();
      _entry = (id: row.id, filter: filter, query: query, offset: _wallScroll.offset);
      _selectGame(row);
      if (animate) _beginMotion(_LibraryMotion.opening, from);
    });
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      if (!mounted || nav != _navigation) return;
      _backFocus.requestFocus();
      var target = _flight == null ? null : _coverAt(_detailCover);
      if (_flight != null && target == null && _detailCover.currentContext != null) {
        WidgetsBinding.instance.ensureVisualUpdate();
        await WidgetsBinding.instance.endOfFrame;
        if (!mounted || nav != _navigation) return;
        target = _coverAt(_detailCover);
      }
      if (_motion == _LibraryMotion.opening) _startMotion(target);
    });
  }

  void returnToOverview({bool animate = true}) {
    final row = selectedRow;
    if (row == null) return;
    final motion = animate && !_window!.reduceMotion && _motion == null;
    final from = motion && tab == 0 ? _coverAt(_detailCover) : null;
    final entry = _entry!;
    final nav = ++_navigation;
    setState(() {
      _finishMotion();
      selectedRow = null;
      if (motion) {
        _outgoingRow = row;
        _beginMotion(_LibraryMotion.returning, from);
      }
    });
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      if (!mounted || nav != _navigation) return;
      final wall = _overview.currentState!;
      final unchanged = entry.filter == filter && entry.query == query;
      if (wall.restorePosition(entry.id, savedOffset: unchanged ? entry.offset : null)) {
        await WidgetsBinding.instance.endOfFrame;
      }
      if (!mounted || nav != _navigation) return;
      if (!settingsOpen && ModalRoute.isCurrentOf(context) == true) wall.focusEntry(entry.id);
      if (_motion == _LibraryMotion.returning) _startMotion(_flight == null ? null : _wallCover(row.id));
    });
  }

  void _returnIfRemoved() {
    final selected = selectedRow;
    if (selected == null ||
        ModalRoute.isCurrentOf(context) != true ||
        widget.model.snapshot?.rows.any((r) => r.id == selected.id) == true) {
      return;
    }
    returnToOverview(animate: false);
    showSnack(context, tr('windows.library.game_missing'));
  }

  KeyEventResult _handleKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent ||
        event.logicalKey != LogicalKeyboardKey.escape ||
        settingsOpen ||
        selectedRow == null ||
        ModalRoute.isCurrentOf(context) != true) {
      return KeyEventResult.ignored;
    }
    final edit = _search.value;
    if (edit.isComposingRangeValid && !edit.composing.isCollapsed) return KeyEventResult.ignored;
    returnToOverview();
    return KeyEventResult.handled;
  }

  Future<void> showIssues(List<(String, Object)> issues) => showDialog<void>(
    context: context,
    builder: (ctx) => AlertDialog(
      title: Text(tr('windows.library.refresh_details')),
      content: SizedBox(
        width: 600,
        child: SingleChildScrollView(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              for (final (title, failure) in issues) ...[
                Text(title, style: Theme.of(ctx).textTheme.titleMedium),
                const SizedBox(height: 8),
                SelectableText('$failure'),
                const SizedBox(height: 16),
              ],
            ],
          ),
        ),
      ),
      actions: [TextButton(onPressed: () => Navigator.pop(ctx), child: Text(tr('windows.library.close')))],
    ),
  );

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final model = widget.model;
    final issues = <(String, Object)>[
      if (model.stateRefreshError case final f?) (tr('windows.library.refresh_failed'), f),
      if (model.error case final f?) (tr('windows.library.read_failed'), f),
    ];
    final rows = model.snapshot?.rows ?? <GameRow>[];
    final searched = filterGames(rows, GameFilter.all, query);
    final visible = filter == GameFilter.all ? searched : searched.where(filter.includes).toList();
    final filterCounts = {
      for (final v in GameFilter.values)
        v: v == filter ? visible.length : v == GameFilter.all ? searched.length : searched.where(v.includes).length,
    };
    if (ModalRoute.isCurrentOf(context) == true && selectedRow != null && !rows.any((r) => r.id == selectedRow!.id)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _returnIfRemoved();
      });
    }
    final scheme = Theme.of(context).colorScheme;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _handleKey,
      child: Scaffold(
        body: Column(
          children: [
            DesktopToolbar(
              actions: [
                _SettingsEntryButton(
                  settingsOpen: settingsOpen,
                  sourceUpdating: model.sourceUpdating,
                  onPressed: _toggleSettings,
                ),
                PopupMenuButton<ThemeMode>(
                  tooltip: tr('windows.library.appearance'),
                  icon: _themeIcon(PatchHubApp.themeModeOf(context)),
                  onSelected: (mode) => setState(() => PatchHubApp.setThemeMode(context, mode)),
                  itemBuilder: (ctx) => [
                    for (final e in {ThemeMode.system: tr('windows.library.theme_system'), ThemeMode.light: tr('windows.library.theme_light'), ThemeMode.dark: tr('windows.library.theme_dark')}.entries)
                      CheckedPopupMenuItem(
                        value: e.key,
                        checked: PatchHubApp.themeModeOf(ctx) == e.key,
                        child: Row(children: [_themeIcon(e.key), const SizedBox(width: 12), Text(e.value)]),
                      ),
                  ],
                ),
              ],
            ),
            Divider(height: 1, color: scheme.outlineVariant),
            if (issues.isNotEmpty)
              MaterialBanner(
                content: Text(issues.map((i) => i.$1).join('；')),
                actions: [
                  TextButton(onPressed: () => showIssues(issues), child: Text(tr('windows.library.view_reason'))),
                  TextButton(onPressed: model.scanning ? null : model.refresh, child: Text(tr('windows.library.retry_read'))),
                ],
              ),
            Expanded(
              child: IndexedStack(
                index: settingsOpen ? 1 : 0,
                children: [
                  ExcludeFocus(
                    excluding: settingsOpen,
                    child: _libraryScene(MediaQuery.sizeOf(context).width, rows, visible, filterCounts),
                  ),
                  ExcludeFocus(excluding: !settingsOpen, child: SettingsPage(model: model)),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget gameDetails(GameRow row) {
    final entries = displayEntries(row);
    final entry = entries.where((e) => e.selectionKey == selectedKey).firstOrNull ?? entries.firstOrNull;
    final patch = entry?.choices.where((p) => patchKey(p) == mirror).firstOrNull ?? entry?.patch;
    final candidate = entry?.candidateFor(row, patch);
    Widget tabs(Widget management) => IndexedStack(
      index: tab,
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (widget.model.transactions.any((r) => r['instance_id'] == row.id && needsRecovery(r)))
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 20),
                child: Card(
                  child: ListTile(
                    leading: const Icon(Icons.info_outline),
                    title: Text(tr('windows.library.unfinished')),
                    trailing: TextButton(onPressed: () => _changeTab(1), child: Text(tr('windows.library.view_issues'))),
                  ),
                ),
              ),
            Expanded(child: management),
          ],
        ),
        RecordsPage(
          key: ValueKey('${row.id}:records:$selectedTransactionId'),
          selectedTransactionId: selectedTransactionId,
          model: widget.model,
          row: row,
        ),
        GameSourcesPage(key: ValueKey('${row.id}:subscriptions'), model: widget.model, row: row),
      ],
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        LayoutBuilder(
          builder: (ctx, c) {
            final scheme = Theme.of(ctx).colorScheme;
            final compact = c.maxWidth < 800, inset = c.maxWidth < 660 ? 16.0 : 24.0;
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                SizedBox(
                  height: compact ? 112 : 158,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      GameArtwork(artwork: artwork.load(row.game['appid'] as int), kind: ArtworkKind.hero),
                      DecoratedBox(
                        decoration: BoxDecoration(
                          gradient: LinearGradient(
                            colors: [scheme.surface, scheme.surface.withValues(alpha: 0.85), scheme.surface.withValues(alpha: 0.15)],
                            stops: const [0, 0.45, 1],
                          ),
                        ),
                      ),
                      DecoratedBox(
                        decoration: BoxDecoration(
                          gradient: LinearGradient(
                            begin: Alignment.topCenter,
                            end: Alignment.bottomCenter,
                            colors: [Colors.transparent, Theme.of(ctx).scaffoldBackgroundColor],
                          ),
                        ),
                      ),
                      Padding(
                        padding: EdgeInsets.fromLTRB(compact ? 20 : 28, 20, 24, 12),
                        child: SingleChildScrollView(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [
                              Wrap(
                                spacing: 12,
                                runSpacing: 8,
                                crossAxisAlignment: WrapCrossAlignment.center,
                                children: [
                                  SelectionArea(
                                    child: Text(
                                      row.name,
                                      style: TextStyle(fontSize: compact ? 24 : 32, fontWeight: FontWeight.w700, height: 1.25, letterSpacing: -0.5),
                                    ),
                                  ),
                                  GameStatus(row: row, emphasized: true, querying: widget.model.queryRunning(row)),
                                ],
                              ),
                              if (entry != null) ...[
                                const SizedBox(height: 6),
                                Text(
                                  '${sourceName((patch?['source_id'] ?? candidate?['source_id']) as String?, widget.model.sources)} · '
                                  '${languageLabel(candidate?['languages'] as List?)} · ${formatLabel(candidate, patch)}',
                                  style: TextStyle(color: scheme.onSurfaceVariant, fontSize: 13),
                                ),
                              ],
                              if (selectionNotice != null) Text(tr(selectionNotice!), style: TextStyle(color: scheme.error)),
                            ],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
                Padding(
                  padding: EdgeInsets.fromLTRB(inset, 0, inset, 8),
                  child: _GameDetailToolbar(row: row, model: widget.model, tab: tab, onTabChanged: _changeTab),
                ),
              ],
            );
          },
        ),
        Expanded(
          child: entry == null
              ? tabs(emptyManagement(row))
              : PatchManagementPage(
                  key: ValueKey('${row.id}:${entry.selectionKey}:${patchKey(patch)}'),
                  model: widget.model,
                  artwork: artwork.load(row.game['appid'] as int),
                  row: row,
                  entry: entry,
                  entries: entries,
                  patch: patch,
                  onEntry: selectEntry,
                  onMirror: (v) => setState(() {
                    mirror = v;
                    selectionNotice = null;
                  }),
                  onRecords: () => _changeTab(1),
                  contentBuilder: tabs,
                  coverAnchorKey: _detailCover,
                  hideCover: _flight?.end != null,
                ),
        ),
      ],
    );
  }

  Widget emptyManagement(GameRow row) => ListView(
    key: PageStorageKey('${row.id}:management-empty'),
    padding: const EdgeInsets.all(20),
    children: [
      paddedCard(
        key: widget.model.queryRunning(row) ? const ValueKey('empty-management-querying') : null,
        child: Column(
          children: widget.model.queryRunning(row)
              ? [
                  SizedBox(width: 28, height: 28, child: CircularProgressIndicator(strokeWidth: 2.5)),
                  SizedBox(height: 12),
                  Text(tr('windows.library.searching_patches')),
                ]
              : [
                  const Icon(Icons.search, size: 40),
                  const SizedBox(height: 12),
                  Text(row.patchInstalled ? tr('windows.library.no_sources') : tr('windows.library.no_result')),
                  TextButton(onPressed: () => _changeTab(2), child: Text(tr('windows.library.view_subscriptions'))),
                ],
        ),
      ),
      paddedCard(padding: const EdgeInsets.symmetric(horizontal: 20), child: GameInformation(row: row)),
    ],
  );
}

class _SettingsEntryButton extends StatelessWidget {
  const _SettingsEntryButton({required this.settingsOpen, required this.sourceUpdating, required this.onPressed});
  final bool settingsOpen, sourceUpdating;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final updating = !settingsOpen && sourceUpdating;
    final theme = Theme.of(context), scheme = theme.colorScheme;
    final dark = theme.brightness == Brightness.dark;
    final accent = dark ? scheme.secondary : scheme.primary;
    final fg = updating ? (dark ? scheme.secondary : scheme.onPrimaryContainer) : scheme.primary;
    final label = settingsOpen ? tr('windows.library.back_game') : updating ? tr('windows.library.updating') : tr('windows.library.settings');
    return Tooltip(
      message: settingsOpen ? tr('windows.library.back_game') : updating ? tr('windows.library.updating_hint') : tr('windows.library.settings'),
      child: TextButton(
        onPressed: onPressed,
        style: TextButton.styleFrom(
          padding: EdgeInsets.zero,
          minimumSize: Size.zero,
          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
          shape: const StadiumBorder(),
          foregroundColor: fg,
        ),
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 220),
          curve: Curves.easeOutCubic,
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          decoration: BoxDecoration(
            color: updating ? (dark ? scheme.surfaceContainer : scheme.primaryContainer) : Colors.transparent,
            borderRadius: BorderRadius.circular(18),
            border: Border.all(color: updating ? accent.withValues(alpha: dark ? 0.32 : 0.28) : Colors.transparent),
          ),
          child: AnimatedSize(
            duration: const Duration(milliseconds: 220),
            curve: Curves.easeOutCubic,
            alignment: Alignment.centerRight,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                AnimatedSwitcher(
                  duration: const Duration(milliseconds: 200),
                  switchInCurve: Curves.easeOutCubic,
                  switchOutCurve: Curves.easeInCubic,
                  transitionBuilder: (child, anim) => FadeTransition(
                    opacity: anim,
                    child: ScaleTransition(scale: Tween<double>(begin: 0.82, end: 1).animate(anim), child: child),
                  ),
                  child: settingsOpen
                      ? Icon(Icons.arrow_back, key: const ValueKey('settings-entry-back'), size: 18, color: fg)
                      : updating
                      ? SizedBox(
                          key: const ValueKey('settings-entry-updating'),
                          width: 15,
                          height: 15,
                          child: CircularProgressIndicator(
                            strokeWidth: 2.2,
                            strokeCap: StrokeCap.round,
                            color: accent,
                            backgroundColor: accent.withValues(alpha: 0.18),
                          ),
                        )
                      : Icon(Icons.settings_outlined, key: const ValueKey('settings-entry-idle'), size: 18, color: fg),
                ),
                const SizedBox(width: 8),
                AnimatedSwitcher(
                  duration: const Duration(milliseconds: 200),
                  switchInCurve: Curves.easeOutCubic,
                  switchOutCurve: Curves.easeInCubic,
                  child: Text(
                    label,
                    key: ValueKey(label),
                    maxLines: 1,
                    softWrap: false,
                    style: theme.textTheme.labelLarge?.copyWith(color: fg, fontWeight: updating ? FontWeight.w600 : FontWeight.w500),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
