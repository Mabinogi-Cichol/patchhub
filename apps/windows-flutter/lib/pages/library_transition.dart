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
  bool shouldReclip(_CoverFlightClip oldClipper) => rect != oldClipper.rect;
}

extension _LibraryScene on _LibraryPageState {
  static const _easing = Cubic(.2, .72, .24, 1);
  static const _fadeIn = Interval(.22, 1);
  static const _fadeOut = Interval(0, .62);

  _CoverAnchor? _wallCover(String id) =>
      _coverAt(_overview.currentState?.posters[id]?.coverKey);

  _CoverAnchor? _coverAt(GlobalKey? key) {
    final anchor = key?.currentContext?.findRenderObject();
    if (anchor is! RenderBox || !anchor.hasSize) return null;
    final stage = _scene.currentContext!.findRenderObject()! as RenderBox;
    final rect = MatrixUtils.transformRect(
      anchor.getTransformTo(stage),
      Offset.zero & anchor.size,
    );
    final viewport = RenderAbstractViewport.maybeOf(anchor);
    final viewportBox = viewport is RenderBox ? viewport as RenderBox : null;
    final clip = viewportBox != null
        ? MatrixUtils.transformRect(
            viewportBox.getTransformTo(stage),
            Offset.zero & viewportBox.size,
          ).intersect(Offset.zero & stage.size)
        : Offset.zero & stage.size;
    final visible = rect.intersect(clip);
    if (!rect.isFinite || visible.isEmpty) return null;

    // A laid-out cover may still be showing the missing/loading placeholder.
    ui.Image? imageIn(RenderObject render) {
      if (render is RenderImage) return render.image;
      ui.Image? image;
      render.visitChildren((child) => image ??= imageIn(child));
      return image;
    }

    final image = imageIn(anchor);
    return image == null
        ? null
        : (bounds: (rect: rect, visible: visible), image: image);
  }

  double get _motionProgress => _easing.transform(_motionController.value);

  Widget _libraryScene(
    double width,
    List<GameRow> rows,
    List<GameRow> visible,
    Map<GameFilter, int> filterCounts,
  ) {
    final row = selectedRow ?? _outgoingRow;
    final wallActive = selectedRow == null;
    final flight = _flight;
    final end = flight?.end;
    return Stack(
      key: _scene,
      fit: StackFit.expand,
      children: [
        Offstage(
          offstage: !wallActive && _motion == null,
          child: ExcludeFocus(
            excluding: !wallActive,
            child: IgnorePointer(
              ignoring: !wallActive,
              child: ExcludeSemantics(
                excluding: !wallActive,
                child: AnimatedBuilder(
                  animation: _motionController,
                  builder: (context, child) => Opacity(
                    opacity: switch (_motion) {
                      _LibraryMotion.opening =>
                        1 - _fadeOut.transform(_motionProgress),
                      _LibraryMotion.returning => _fadeIn.transform(
                        _motionProgress,
                      ),
                      null => 1,
                    },
                    alwaysIncludeSemantics: true,
                    child: child,
                  ),
                  child: _LibraryOverview(
                    key: _overview,
                    model: widget.model,
                    rows: rows,
                    visible: visible,
                    filter: filter,
                    filterCounts: filterCounts,
                    search: _search,
                    scroll: _wallScroll,
                    artwork: artwork,
                    hiddenCoverId: end == null ? null : row?.id,
                    onSearchChanged: _changeQuery,
                    onFilterChanged: _changeFilter,
                    onOpenGame: openGameFromOverview,
                  ),
                ),
              ),
            ),
          ),
        ),
        if (row != null)
          ExcludeFocus(
            excluding: wallActive,
            child: IgnorePointer(
              ignoring: wallActive,
              child: ExcludeSemantics(
                excluding: wallActive,
                child: Row(
                  children: [
                    AnimatedBuilder(
                      animation: _motionController,
                      builder: (context, child) => FractionalTranslation(
                        key: const ValueKey('library-sidebar-slide'),
                        translation: Offset(switch (_motion) {
                          _LibraryMotion.opening => _motionProgress - 1,
                          _LibraryMotion.returning => -_motionProgress,
                          null => 0,
                        }, 0),
                        child: child,
                      ),
                      child: Row(
                        children: [
                          _LibrarySidebar(
                            width: width,
                            model: widget.model,
                            rows: rows,
                            visible: visible,
                            filter: filter,
                            filterCounts: filterCounts,
                            search: _search,
                            backFocus: _backFocus,
                            selectedId: row.id,
                            scroll: scroll,
                            artwork: artwork,
                            onQueryChanged: _changeQuery,
                            onFilterChanged: _changeFilter,
                            onSelectGame: selectGame,
                            onReturnToOverview: returnToOverview,
                          ),
                          const VerticalDivider(width: 1),
                        ],
                      ),
                    ),
                    Expanded(
                      child: AnimatedBuilder(
                        animation: _motionController,
                        builder: (context, child) => Opacity(
                          key: const ValueKey('library-detail-fade'),
                          opacity: switch (_motion) {
                            _LibraryMotion.opening => _fadeIn.transform(
                              _motionProgress,
                            ),
                            _LibraryMotion.returning =>
                              1 - _fadeOut.transform(_motionProgress),
                            null => 1,
                          },
                          alwaysIncludeSemantics: true,
                          child: child,
                        ),
                        child: ColoredBox(
                          color: Theme.of(context).scaffoldBackgroundColor,
                          child: gameDetails(row),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        if (flight != null && end != null)
          AnimatedBuilder(
            animation: _motionController,
            builder: (context, child) {
              const wallRadius = BorderRadius.vertical(top: Radius.circular(8));
              const detailRadius = BorderRadius.all(Radius.circular(12));
              final entering = _motion == _LibraryMotion.opening;
              final progress = _motionProgress;
              final rect = Rect.lerp(flight.start.rect, end.rect, progress)!;
              final visible = Rect.lerp(
                flight.start.visible,
                end.visible,
                progress,
              )!;
              return Positioned.fromRect(
                rect: rect,
                child: IgnorePointer(
                  child: ClipRect(
                    clipper: _CoverFlightClip(visible.shift(-rect.topLeft)),
                    child: ClipRRect(
                      borderRadius: BorderRadius.lerp(
                        entering ? wallRadius : detailRadius,
                        entering ? detailRadius : wallRadius,
                        progress,
                      )!,
                      child: child,
                    ),
                  ),
                ),
              );
            },
            child: RawImage(
              key: const ValueKey('library-cover-flight'),
              image: flight.image,
              fit: BoxFit.cover,
            ),
          ),
      ],
    );
  }
}
