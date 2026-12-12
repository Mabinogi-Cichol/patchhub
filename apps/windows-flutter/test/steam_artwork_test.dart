import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/steam_artwork.dart';

import 'support/test_harness.dart';

void _touch(String path) => File(path)
  ..createSync(recursive: true)
  ..writeAsBytesSync([0]);

void main() {
  test('resolves custom art, Steam language defaults, loginusers fallback, and refresh', () async {
    final root = tempTestDir('steam-art-');
    // Default localized and neutral art
    _touch('${root.path}/appcache/librarycache/42/library_600x900.jpg');
    _touch('${root.path}/appcache/librarycache/42/sub/library_600x900_schinese.jpg');
    _touch('${root.path}/appcache/librarycache/42/library_hero.jpg');
    _touch('${root.path}/appcache/librarycache/42/library_hero_blur.jpg');

    // loginusers.vdf MostRecent -> 76561197960265728 + 12345 = 76561197960278073
    File('${root.path}/config/loginusers.vdf')
      ..createSync(recursive: true)
      ..writeAsStringSync('"users" { "76561197960278073" { "MostRecent" "1" } }');

    var lang = 'schinese';
    final store = SteamArtworkStore(
      context: () async => {'root': root.path, 'activeUser': 0},
      languageForRoot: (_) => lang,
    );

    final art1 = await store.load(42);
    expect(art1.cover, endsWith('library_600x900_schinese.jpg'));
    expect(art1.hero, endsWith('library_hero.jpg'));
    expect(art1.revision, 0);

    // Custom art for active account overrides default; language fallback to neutral
    _touch('${root.path}/userdata/12345/config/grid/42p.png');
    _touch('${root.path}/userdata/12345/config/grid/42_hero.webp');
    lang = 'japanese';
    store.refresh();
    final art2 = await store.load(42);
    expect(art2.cover, endsWith('42p.png'));
    expect(art2.hero, endsWith('42_hero.webp'));
    expect(art2.revision, 1);

    // Another account's custom art is never mixed
    _touch('${root.path}/userdata/99999/config/grid/77p.png');
    final artOther = await store.load(77);
    expect(artOther.cover, isNull);
  });
}
