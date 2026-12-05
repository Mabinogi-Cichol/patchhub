import 'dart:io';

import 'package:flutter/services.dart';

class SteamArtwork {
  const SteamArtwork({
    this.hero,
    this.cover,
    this.thumbnail,
    this.diagnostics = const [],
    this.revision = 0,
  });
  final String? hero;
  final String? cover;
  final String? thumbnail;
  final List<String> diagnostics;
  final int revision;
}

typedef _ArtworkLibrary = ({
  String? root,
  List<File> custom,
  List<String> diagnostics,
});

/// Reads only the selected Steam account and the requested app's image folder.
class SteamArtworkStore {
  SteamArtworkStore({
    Future<Map<String, dynamic>?> Function()? context,
    this.languageForRoot,
  }) : _context = context ?? _nativeContext;

  final Future<Map<String, dynamic>?> Function() _context;
  final String? Function(String root)? languageForRoot;
  Future<_ArtworkLibrary>? _library;
  final _apps = <int, Future<SteamArtwork>>{};
  int _revision = 0;

  static Future<Map<String, dynamic>?> _nativeContext() =>
      const MethodChannel('patchhub/desktop')
          .invokeMapMethod<String, dynamic>('steamArtworkContext');

  Future<SteamArtwork> load(int appid) =>
      _apps.putIfAbsent(appid, () => _load(appid));

  void refresh() {
    _revision++;
    _apps.clear();
    _library = null;
  }

  Future<({String? root, String? user, List<String> diagnostics})>
  _locate() async {
    final diagnostics = <String>[];
    String? root;
    try {
      final value = await _context();
      root = value?['root'] as String?;
      if (root == null) {
        return (root: null, user: null, diagnostics: diagnostics);
      }
      final active = value?['activeUser'] as int? ?? 0;
      if (active != 0) {
        return (root: root, user: '$active', diagnostics: diagnostics);
      }
      // Steam uses a 64-bit ID here, while userdata directories use account IDs.
      final login = File('$root/config/loginusers.vdf');
      if (await login.exists()) {
        final text = await login.readAsString();
        final recent =
            RegExp(r'"(\d{17})"\s*\{((?:"(?:\\.|[^"\\])*"|[^{}"])*)\}')
                .allMatches(text)
                .where(
                  (m) => RegExp(
                    r'"MostRecent"\s*"1"',
                    caseSensitive: false,
                  ).hasMatch(m[2]!),
                )
                .toList();
        if (recent.length == 1) {
          final account = int.parse(recent.single[1]!) - 76561197960265728;
          return (root: root, user: '$account', diagnostics: diagnostics);
        }
      }
      return (root: root, user: null, diagnostics: diagnostics);
    } on MissingPluginException {
      // No Windows host in widget tests or unsupported platforms.
      return (root: null, user: null, diagnostics: diagnostics);
    } on PlatformException catch (error) {
      diagnostics.add('Steam 图片位置读取失败：${error.message}');
      return (root: null, user: null, diagnostics: diagnostics);
    } on FileSystemException catch (error) {
      diagnostics.add('Steam 最近账号读取失败：$error');
      // The root remains usable when account metadata is unavailable.
      return (root: root, user: null, diagnostics: diagnostics);
    }
  }

  static final _imageExtension = RegExp(r'\.(png|jpe?g|webp)$');

  static String _basename(File file) =>
      file.uri.pathSegments.last.toLowerCase();

  Future<List<File>> _listImages(
    Directory directory,
    List<String> diagnostics, {
    bool recursive = false,
  }) async {
    final files = <File>[];
    try {
      if (!await directory.exists()) return files;
      await for (final entity in directory.list(recursive: recursive)) {
        if (entity is File && _imageExtension.hasMatch(_basename(entity))) {
          files.add(entity);
        }
      }
    } on FileSystemException catch (error) {
      diagnostics.add('Steam 图片目录读取失败：$error');
    }
    return files;
  }

  Future<_ArtworkLibrary> _loadLibrary() async {
    final (:root, :user, :diagnostics) = await _locate();
    final custom = root != null && user != null
        ? await _listImages(
            Directory('$root/userdata/$user/config/grid'),
            diagnostics,
          )
        : const <File>[];
    return (root: root, custom: custom, diagnostics: diagnostics);
  }

  Future<SteamArtwork> _load(int appid) async {
    final revision = _revision;
    final library = await (_library ??= _loadLibrary());
    final root = library.root;
    final diagnostics = [...library.diagnostics];
    if (root == null) return SteamArtwork(diagnostics: diagnostics);
    final defaults = await _listImages(
      Directory('$root/appcache/librarycache/$appid'),
      diagnostics,
      recursive: true,
    );
    defaults.sort((a, b) {
      return a.path.compareTo(b.path);
    });
    String? findCustom(String suffix) => library.custom
        .where((file) => _basename(file).split('.').first == '$appid$suffix')
        .firstOrNull
        ?.uri
        .toFilePath();
    final language = languageForRoot?.call(root)?.trim().toLowerCase();
    String? exactDefault(String stem) => defaults
        .where((file) {
          final name = _basename(file).split('.').first;
          return name == stem;
        })
        .firstOrNull
        ?.uri
        .toFilePath();
    String? findDefault(String stem) =>
        (language == null || language.isEmpty
            ? null
            : exactDefault('${stem}_$language')) ??
        exactDefault(stem);
    final customCover = findCustom('p');
    final customHeader = findCustom('');
    final cover =
        customCover ??
        findDefault('library_600x900') ??
        findDefault('library_capsule');
    final header =
        customHeader ?? findDefault('library_header') ?? findDefault('header');
    return SteamArtwork(
      hero: findCustom('_hero') ?? findDefault('library_hero'),
      cover: cover,
      thumbnail: customHeader ?? customCover ?? cover ?? header,
      diagnostics: diagnostics,
      revision: revision,
    );
  }
}
