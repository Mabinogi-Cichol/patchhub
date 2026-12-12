part of 'library_page.dart';

enum _LibraryMotion { opening, returning }
typedef _CoverBounds = ({Rect rect, Rect visible});
typedef _CoverAnchor = ({_CoverBounds bounds, ui.Image image});

class _CoverFlight {
  _CoverFlight(this.start, this.image);
  final _CoverBounds start;
  final ui.Image image;
  _CoverBounds? end;
}

class _CoverFlightClip extends CustomClipper<Rect> {
  const _CoverFlightClip(this.rect);
  final Rect rect;
  @override
  Rect getClip(Size size) => rect;
  @override
  bool shouldReclip(_CoverFlightClip old) => rect != old.rect;
}

Widget _inactiveLayer(bool inactive, Widget child) => ExcludeFocus(
  excluding: inactive,
  child: IgnorePointer(ignoring: inactive, child: ExcludeSemantics(excluding: inactive, child: child)),
);

extension _LibraryScene on _LibraryPageState {
  static const _easing = Cubic(.2, .72, .24, 1), _fadeIn = Interval(.22, 1), _fadeOut = Interval(0, .62);

  _CoverAnchor? _wallCover(String id) => _coverAt(_overview.currentState?.posters[id]?.coverKey);

  _CoverAnchor? _coverAt(GlobalKey? key) {
    final anchor = key?.currentContext?.findRenderObject();
    if (anchor is! RenderBox || !anchor.hasSize) return null;
    final stage = _scene.currentContext!.findRenderObject()! as RenderBox;
    final rect = MatrixUtils.transformRect(anchor.getTransformTo(stage), Offset.zero & anchor.size);
    final viewport = RenderAbstractViewport.maybeOf(anchor);
    final viewportBox = viewport is RenderBox ? viewport as RenderBox : null;
    final clip = viewportBox != null
        ? MatrixUtils.transformRect(viewportBox.getTransformTo(stage), Offset.zero & viewportBox.size).intersect(Offset.zero & stage.size)
        : Offset.zero & stage.size;
    final visible = rect.intersect(clip);
    if (!rect.isFinite || visible.isEmpty) return null;
    ui.Image? imageIn(RenderObject r) {
      if (r is RenderImage) return r.image;
      ui.Image? img;
      r.visitChildren((c) => img ??= imageIn(c));
      return img;
    }
    final image = imageIn(anchor);
    return image == null ? null : (bounds: (rect: rect, visible: visible), image: image);
  }

  double get _motionProgress => _easing.transform(_motionController.value);

  Widget _libraryScene(double width, List<GameRow> rows, List<GameRow> visible, Map<GameFilter, int> filterCounts) {
    final row = selectedRow ?? _outgoingRow, wallActive = selectedRow == null, flight = _flight, end = flight?.end;
    return Stack(
      key: _scene,
      fit: StackFit.expand,
      children: [
        Offstage(
          offstage: !wallActive && _motion == null,
          child: _inactiveLayer(
            !wallActive,
            AnimatedBuilder(
              animation: _motionController,
              builder: (_, child) => Opacity(
                opacity: switch (_motion) {
                  _LibraryMotion.opening => 1 - _fadeOut.transform(_motionProgress),
                  _LibraryMotion.returning => _fadeIn.transform(_motionProgress),
                  null => 1,
                },
                alwaysIncludeSemantics: true,
                child: child,
              ),
              child: _LibraryOverview(
                key: _overview, model: widget.model, rows: rows, visible: visible, filter: filter,
                filterCounts: filterCounts, search: _search, scroll: _wallScroll, artwork: artwork,
                hiddenCoverId: end == null ? null : row?.id,
                onSearchChanged: _changeQuery, onFilterChanged: _changeFilter, onOpenGame: openGameFromOverview,
              ),
            ),
          ),
        ),
        if (row != null)
          _inactiveLayer(
            wallActive,
            Row(children: [
              AnimatedBuilder(
                animation: _motionController,
                builder: (_, child) => FractionalTranslation(
                  key: const ValueKey('library-sidebar-slide'),
                  translation: Offset(switch (_motion) {
                    _LibraryMotion.opening => _motionProgress - 1,
                    _LibraryMotion.returning => -_motionProgress,
                    null => 0,
                  }, 0),
                  child: child,
                ),
                child: Row(children: [
                  _LibrarySidebar(
                    width: width, model: widget.model, rows: rows, visible: visible, filter: filter,
                    filterCounts: filterCounts, search: _search, backFocus: _backFocus, selectedId: row.id,
                    scroll: scroll, artwork: artwork, onQueryChanged: _changeQuery, onFilterChanged: _changeFilter,
                    onSelectGame: selectGame, onReturnToOverview: returnToOverview,
                  ),
                  const VerticalDivider(width: 1),
                ]),
              ),
              Expanded(
                child: AnimatedBuilder(
                  animation: _motionController,
                  builder: (_, child) => Opacity(
                    key: const ValueKey('library-detail-fade'),
                    opacity: switch (_motion) {
                      _LibraryMotion.opening => _fadeIn.transform(_motionProgress),
                      _LibraryMotion.returning => 1 - _fadeOut.transform(_motionProgress),
                      null => 1,
                    },
                    alwaysIncludeSemantics: true,
                    child: child,
                  ),
                  child: ColoredBox(color: Theme.of(context).scaffoldBackgroundColor, child: gameDetails(row)),
                ),
              ),
            ]),
          ),
        if (flight != null && end != null)
          AnimatedBuilder(
            animation: _motionController,
            builder: (_, child) {
              const wallR = BorderRadius.vertical(top: Radius.circular(8)), detailR = BorderRadius.all(Radius.circular(12));
              final entering = _motion == _LibraryMotion.opening, p = _motionProgress;
              final rect = Rect.lerp(flight.start.rect, end.rect, p)!, vis = Rect.lerp(flight.start.visible, end.visible, p)!;
              return Positioned.fromRect(
                rect: rect,
                child: IgnorePointer(
                  child: ClipRect(
                    clipper: _CoverFlightClip(vis.shift(-rect.topLeft)),
                    child: ClipRRect(
                      borderRadius: BorderRadius.lerp(entering ? wallR : detailR, entering ? detailR : wallR, p)!,
                      child: child,
                    ),
                  ),
                ),
              );
            },
            child: RawImage(key: const ValueKey('library-cover-flight'), image: flight.image, fit: BoxFit.cover),
          ),
      ],
    );
  }
}
