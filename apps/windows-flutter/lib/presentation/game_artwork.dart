import '../i18n/app_i18n.dart';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../host/steam_artwork.dart';

class GameArtwork extends StatelessWidget {
  const GameArtwork({super.key, required this.artwork, this.kind = ArtworkKind.thumbnail});
  final Future<SteamArtwork> artwork;
  final ArtworkKind kind;

  @override
  Widget build(BuildContext context) => FutureBuilder<SteamArtwork>(
    future: artwork,
    builder: (ctx, snap) {
      Localizations.localeOf(ctx);
      final art = snap.connectionState == ConnectionState.done ? snap.data : null;
      final path = switch (kind) {
        ArtworkKind.hero => art?.hero,
        ArtworkKind.cover => art?.cover,
        ArtworkKind.thumbnail => art?.thumbnail,
      };
      final scheme = Theme.of(ctx).colorScheme;
      Widget placeholder([String? diagnostic]) => Tooltip(
        message: diagnostic ?? (art?.diagnostics.isNotEmpty == true ? art!.diagnostics.join('\n') : tr('windows.library.artwork_empty')),
        child: ColoredBox(
          color: scheme.surfaceContainer,
          child: Center(
            child: Icon(
              Icons.sports_esports_outlined,
              size: kind == ArtworkKind.cover ? 40 : 24,
              color: scheme.onSurfaceVariant.withValues(alpha: 0.5),
            ),
          ),
        ),
      );
      if (path == null) return placeholder(snap.hasError ? '${snap.error}' : null);
      return LayoutBuilder(
        builder: (ctx, c) {
          final ratio = MediaQuery.devicePixelRatioOf(ctx);
          final headerThumb = kind == ArtworkKind.thumbnail && path != art?.cover;
          final width = kind == ArtworkKind.cover ? math.max(256.0, c.maxWidth) : c.maxWidth;
          return Image(
            image: ResizeImage.resizeIfNeeded(
              headerThumb ? null : (width * ratio).ceil(),
              headerThumb ? (c.maxHeight * ratio).ceil() : null,
              _ArtworkFileImage(File(path), art!.revision),
            ),
            key: ValueKey(path),
            fit: BoxFit.cover,
            alignment: kind == ArtworkKind.hero ? Alignment.centerRight : Alignment.center,
            excludeFromSemantics: true,
            errorBuilder: (_, error, _) => placeholder(tr('windows.library.image_error', {'path': path, 'error': error})),
          );
        },
      );
    },
  );
}

enum ArtworkKind { hero, cover, thumbnail }

class _ArtworkFileImage extends FileImage {
  const _ArtworkFileImage(super.file, this.revision);
  final int revision;
  @override
  bool operator ==(Object other) => other is _ArtworkFileImage && super == other && revision == other.revision;
  @override
  int get hashCode => Object.hash(super.hashCode, revision);
}
