import '../i18n/app_i18n.dart';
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
  final String? hero, cover, thumbnail;
  final List<String> diagnostics;
  final int revision;
}

typedef _ArtworkLibrary = ({String? root, List<File> custom, List<String> diagnostics});

class SteamArtworkStore {
  SteamArtworkStore({Future<Map<String, dynamic>?> Function()? context, this.languageForRoot})
    : _context = context ?? _nativeContext;
  final Future<Map<String, dynamic>?> Function() _context;
  final String? Function(String root)? languageForRoot;
  Future<_ArtworkLibrary>? _library;
  final _apps = <int, Future<SteamArtwork>>{};
  int _revision = 0;

  static Future<Map<String, dynamic>?> _nativeContext() =>
      const MethodChannel('patchhub/desktop').invokeMapMethod<String, dynamic>('steamArtworkContext');

  Future<SteamArtwork> load(int appid) => _apps.putIfAbsent(appid, () => _load(appid));

  void refresh() {
    _revision++;
    _apps.clear();
    _library = null;
  }

  Future<({String? root, String? user, List<String> diagnostics})> _locate() async {
    final diagnostics = <String>[];
    String? root;
    try {
      final value = await _context();
      root = value?['root'] as String?;
      if (root == null) return (root: null, user: null, diagnostics: diagnostics);
      final active = value?['activeUser'] as int? ?? 0;
      if (active != 0) return (root: root, user: '$active', diagnostics: diagnostics);
      final login = File('$root/config/loginusers.vdf');
      if (await login.exists()) {
        final recent = RegExp(r'"(\d{17})"\s*\{((?:"(?:\\.|[^"\\])*"|[^{}"])*)\}')
            .allMatches(await login.readAsString())
            .where((m) => RegExp(r'"MostRecent"\s*"1"', caseSensitive: false).hasMatch(m[2]!))
            .toList();
        if (recent.length == 1) {
          return (root: root, user: '${int.parse(recent.single[1]!) - 76561197960265728}', diagnostics: diagnostics);
        }
      }
      return (root: root, user: null, diagnostics: diagnostics);
    } on MissingPluginException {
      return (root: null, user: null, diagnostics: diagnostics);
    } on PlatformException catch (e) {
      diagnostics.add(tr('windows.library.location_error', {'error': e.message}));
      return (root: null, user: null, diagnostics: diagnostics);
    } on FileSystemException catch (e) {
      diagnostics.add(tr('windows.library.account_error', {'error': e}));
      return (root: root, user: null, diagnostics: diagnostics);
    }
  }

  static final _imageExt = RegExp(r'\.(png|jpe?g|webp)$');
  static String _basename(File file) => file.uri.pathSegments.last.toLowerCase();

  Future<List<File>> _listImages(Directory dir, List<String> diagnostics, {bool recursive = false}) async {
    final files = <File>[];
    try {
      if (!await dir.exists()) return files;
      await for (final entity in dir.list(recursive: recursive)) {
        if (entity is File && _imageExt.hasMatch(_basename(entity))) files.add(entity);
      }
    } on FileSystemException catch (e) {
      diagnostics.add(tr('windows.library.directory_error', {'error': e}));
    }
    return files;
  }

  Future<_ArtworkLibrary> _loadLibrary() async {
    final (:root, :user, :diagnostics) = await _locate();
    final custom = root != null && user != null
        ? await _listImages(Directory('$root/userdata/$user/config/grid'), diagnostics)
        : const <File>[];
    return (root: root, custom: custom, diagnostics: diagnostics);
  }

  Future<SteamArtwork> _load(int appid) async {
    final revision = _revision;
    final library = await (_library ??= _loadLibrary());
    final root = library.root;
    final diagnostics = [...library.diagnostics];
    if (root == null) return SteamArtwork(diagnostics: diagnostics);
    final defaults = await _listImages(Directory('$root/appcache/librarycache/$appid'), diagnostics, recursive: true)
      ..sort((a, b) => a.path.compareTo(b.path));
    String? pick(List<File> list, String stem) =>
        list.where((f) => _basename(f).split('.').first == stem).firstOrNull?.uri.toFilePath();
    final lang = languageForRoot?.call(root)?.trim().toLowerCase();
    String? findDefault(String stem) =>
        (lang == null || lang.isEmpty ? null : pick(defaults, '${stem}_$lang')) ?? pick(defaults, stem);
    final customCover = pick(library.custom, '${appid}p');
    final customHeader = pick(library.custom, '$appid');
    final cover = customCover ?? findDefault('library_600x900') ?? findDefault('library_capsule');
    final header = customHeader ?? findDefault('library_header') ?? findDefault('header');
    return SteamArtwork(
      hero: pick(library.custom, '${appid}_hero') ?? findDefault('library_hero'),
      cover: cover,
      thumbnail: customHeader ?? customCover ?? cover ?? header,
      diagnostics: diagnostics,
      revision: revision,
    );
  }
}
