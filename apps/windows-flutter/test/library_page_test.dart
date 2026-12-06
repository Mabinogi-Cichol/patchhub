import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/steam_artwork.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:patchhub_windows/presentation/game_artwork.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

class FixtureClient extends CoreClient {
  FixtureClient()
    : super(CorePaths(binary: '', stateDirectory: ''), const WireProtocol());
  bool fail = false;
  int scans = 0;
  @override
  Future<Map<String, dynamic>> capabilities() async => {};
  @override
  Future<Object?> call(
    String method, [
    Map<String, Object?> args = const {},
  ]) async {
    if (fail) throw const CoreError('scan_failed', '磁盘不可访问');
    if (method == 'list_sources') {
      return {
        'settings_revision': 1,
        'automatic_updates': {'on_open': [], 'periodic': []},
        'sources': <Map<String, dynamic>>[],
      };
    }
    if (method != 'scan') return <Map<String, dynamic>>[];
    scans++;
    return {
      'diagnostics': [],
      'pending_match_instances': <String>[],
      'installs': [
        {
          'game': {
            'instance_id': 'one',
            'appid': 1,
            'name': '未匹配游戏',
            'localized_name': null,
            'library_path': r'\\?\F:\SteamLibrary',
            'install_path':
                r'\\?\F:\SteamLibrary\steamapps\common\Unmatched Game',
            'availability': 'installed',
            'kind': 'game',
          },
          'patch_installed': false,
          'patches': [],
          'diagnostics': [],
        },
      ],
    };
  }
}

void main() {
  testWidgets('shows scan progress and the empty library on first read', (
    tester,
  ) async {
    final model = _WallFixtureModel();
    model.snapshot = null;
    model.scanning = true;
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pump();
    expect(find.text('正在扫描游戏库'), findsOneWidget);
    final scan = find.widgetWithText(OutlinedButton, '正在扫描');
    expect(tester.widget<OutlinedButton>(scan).onPressed, isNull);
    model.finishScan([]);
    await tester.pumpAndSettle();
    expect(find.text('未发现已安装游戏'), findsOneWidget);
    expect(
      tester
          .widget<OutlinedButton>(
            find.widgetWithText(OutlinedButton, '重新扫描游戏库'),
          )
          .onPressed,
      isNotNull,
    );
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('wall searches by original name, localized name and AppID', (
    tester,
  ) async {
    final model = _WallFixtureModel(filler: 4);
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    expect(find.text('游戏库'), findsOneWidget);
    expect(find.text('全部游戏  6'), findsOneWidget);
    expect(find.text('已安装补丁  1'), findsOneWidget);
    expect(find.text('测试游戏'), findsNWidgets(2));
    expect(find.text(r'F:\Library-a'), findsOneWidget);
    expect(find.text(r'F:\Library-b'), findsOneWidget);
    expect(find.text(r'F:\Library-extra-0'), findsNothing);
    final search = find.byType(TextField).first;
    for (final query in ['Original name', '测试游戏', '42']) {
      await tester.enterText(search, query);
      await tester.pumpAndSettle();
      expect(find.text('全部游戏  2'), findsOneWidget);
      expect(_poster('a'), findsOneWidget);
      expect(_poster('b'), findsOneWidget);
    }
    await tester.tap(find.text('已安装补丁  1'));
    await tester.pumpAndSettle();
    expect(_poster('a'), findsOneWidget);
    expect(_poster('b'), findsNothing);
    await tester.enterText(search, '不存在');
    await tester.pumpAndSettle();
    expect(find.text('没有符合条件的游戏'), findsOneWidget);
    await tester.tap(find.text('清除搜索'));
    await tester.pumpAndSettle();
    expect(_poster('a'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('wall and sidebar share filter order, icons and selection', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1180, 760);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final model = _WallFixtureModel(filler: 1);
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    const filters = {
      GameFilter.matched: Icons.science_outlined,
      GameFilter.installed: Icons.task_alt,
      GameFilter.all: Icons.grid_view_rounded,
      GameFilter.attention: Icons.error_outline,
    };
    Finder category(GameFilter filter) => find.byKey(ValueKey(filter));
    bool wallSelected(GameFilter filter) =>
        tester.widget<ChoiceChip>(category(filter)).selected;
    final wallOrder = [
      for (final chip in tester.widgetList<ChoiceChip>(find.byType(ChoiceChip)))
        (chip.key as ValueKey<GameFilter>).value,
    ];
    expect(wallOrder, filters.keys);
    expect(wallSelected(GameFilter.matched), isTrue);
    expect(_poster('extra-0'), findsNothing);
    for (final entry in filters.entries) {
      expect(
        (tester.widget<ChoiceChip>(category(entry.key)).avatar! as Icon).icon,
        entry.value,
      );
    }

    await tester.tap(category(GameFilter.all));
    await tester.pumpAndSettle();
    await tester.tap(_poster('a'));
    await tester.pumpAndSettle();
    final all = category(GameFilter.all);
    expect(
      tester.widget<Material>(all).color,
      Theme.of(tester.element(all)).colorScheme.primaryContainer,
    );
    expect(find.text('其他游戏 0'), findsOneWidget);
    double previousTop = 0;
    for (final entry in filters.entries) {
      final item = category(entry.key);
      final top = tester.getTopLeft(item).dy;
      expect(top, greaterThan(previousTop));
      previousTop = top;
      expect(
        find.descendant(of: item, matching: find.byIcon(entry.value)),
        findsOneWidget,
      );
    }
    await tester.enterText(find.byType(TextField).first, '42');
    await tester.pumpAndSettle();
    expect(find.descendant(of: all, matching: find.text('2')), findsOneWidget);
    await tester.tap(category(GameFilter.installed));
    await tester.pumpAndSettle();
    await tester.tap(find.text('返回游戏库'));
    await tester.pumpAndSettle();
    expect(wallSelected(GameFilter.installed), isTrue);
    expect(find.text('全部游戏  2'), findsOneWidget);
    expect(find.text('42'), findsOneWidget);
    expect(_poster('a'), findsOneWidget);
    expect(_poster('b'), findsNothing);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('restores the entry offset and focus after settings and Escape', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1180, 760);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final model = _WallFixtureModel(filler: 25);
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    await tester.tap(find.text('全部游戏  27'));
    await tester.pumpAndSettle();
    final grid = tester.widget<GridView>(find.byType(GridView));
    expect(
      (grid.gridDelegate as SliverGridDelegateWithFixedCrossAxisCount)
          .crossAxisCount,
      6,
    );
    grid.controller!.jumpTo(450);
    await tester.pumpAndSettle();
    final entryFocus = _posterFocus(tester, 'extra-6');
    entryFocus.requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pumpAndSettle();
    final back = find.widgetWithText(TextButton, '返回游戏库');
    expect(tester.widget<TextButton>(back).focusNode!.hasPrimaryFocus, isTrue);
    expect(
      tester.getRect(back).bottom,
      lessThan(tester.getRect(find.byType(TextField).first).top),
    );
    await tester.tap(find.widgetWithText(TextButton, '设置'));
    await tester.pumpAndSettle();
    expect(back, findsNothing);
    await tester.tap(find.widgetWithText(TextButton, '返回游戏'));
    await tester.pumpAndSettle();
    expect(back, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(grid.controller!.offset, 450);
    expect(entryFocus.hasPrimaryFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    final search = find.byType(TextField).first;
    await tester.enterText(search, '测试游戏');
    await tester.pumpAndSettle();
    final edit = tester.widget<EditableText>(find.byType(EditableText).first);
    edit.controller.value = edit.controller.value.copyWith(
      composing: const TextRange(start: 0, end: 2),
    );
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(back, findsOneWidget);
    edit.controller.clearComposing();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text('全部游戏  2'), findsOneWidget);
    expect(
      tester
          .widget<EditableText>(find.byType(EditableText).first)
          .focusNode
          .hasPrimaryFocus,
      isTrue,
    );
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('keeps removed details until the active dialog closes', (
    tester,
  ) async {
    final model = _WallFixtureModel();
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    await tester.tap(_poster('a'));
    await tester.pumpAndSettle();
    final library = tester.element(find.byType(LibraryPage));
    unawaited(
      showDialog<void>(
        context: library,
        builder: (context) => const AlertDialog(title: Text('当前弹窗')),
      ),
    );
    await tester.pumpAndSettle();
    model.remove('a');
    await tester.pumpAndSettle();
    expect(find.text('当前弹窗'), findsOneWidget);
    expect(find.text('返回游戏库'), findsOneWidget);
    expect(find.text('该游戏已不在当前游戏库'), findsNothing);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text('当前弹窗'), findsNothing);
    expect(find.text('返回游戏库'), findsNothing);
    expect(find.text('该游戏已不在当前游戏库'), findsOneWidget);
    expect(_poster('b'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('flies to the patch cover and returns to the active instance', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1180, 760);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final model = _WallFixtureModel();
    final artwork = _WallArtwork();
    Finder cover(Finder parent) => find.descendant(
      of: parent,
      matching: find.byWidgetPredicate(
        (w) => w is GameArtwork && w.kind == ArtworkKind.cover,
      ),
    );
    final art = find.descendant(of: _poster('a'), matching: find.byType(Image));
    await tester.runAsync(() async {
      await tester.pumpWidget(
        PatchHubApp(
          home: LibraryPage(model: model, artwork: artwork),
        ),
      );
      await tester.pumpAndSettle();
      await precacheImage(tester.widget<Image>(art).image, tester.element(art));
    });
    await tester.pumpAndSettle();
    final a = tester.getRect(cover(_poster('a')));
    final b = tester.getRect(cover(_poster('b')));
    final flight = find.byKey(const ValueKey('library-cover-flight'));
    final fade = find.byKey(const ValueKey('library-detail-fade'));
    final slide = find.byKey(const ValueKey('library-sidebar-slide'));
    await tester.tap(_poster('a'));
    await tester.pump();
    await tester.pump();
    await tester.pump();
    expect(flight, findsOneWidget);
    expect(tester.getRect(flight), a);
    expect(tester.widget<FractionalTranslation>(slide).translation.dx, -1);
    final detail = tester.getRect(fade);
    await tester.pump(const Duration(milliseconds: 100));
    expect(tester.getRect(flight).left, greaterThan(a.left));
    expect(tester.getRect(fade), detail);
    expect(tester.widget<Opacity>(fade).opacity, inExclusiveRange(0, 1));
    await tester.pumpAndSettle();
    expect(tester.getRect(fade), detail);
    expect(flight, findsNothing);
    await tester.tap(find.text(r'F:\Library-b'));
    await tester.pumpAndSettle();
    final patch = tester.getRect(cover(fade));
    await tester.tap(find.text('返回游戏库'));
    await tester.pump();
    await tester.pump();
    expect(tester.getRect(flight), patch);
    await tester.pump(const Duration(milliseconds: 235));
    expect(tester.getRect(flight).left, closeTo(b.left, 2));
    expect(tester.getRect(flight).left, isNot(closeTo(a.left, 2)));
    await tester.pumpAndSettle();
    expect(_posterFocus(tester, 'a').hasPrimaryFocus, isTrue);
    expect(flight, findsNothing);

    await tester.tap(_poster('a'));
    await tester.pumpAndSettle();
    await tester.tap(find.text(r'F:\Library-b'));
    await tester.pumpAndSettle();
    final installed = find.text('已安装补丁').hitTestable().first;
    await tester.tap(installed);
    await tester.pumpAndSettle();
    expect(cover(fade), findsOneWidget);
    await tester.tap(find.text('返回游戏库'));
    await tester.pump();
    await tester.pump();
    expect(flight, findsNothing);
    await tester.pumpAndSettle();
    expect(_poster('b'), findsNothing);
    expect(_posterFocus(tester, 'a').hasPrimaryFocus, isTrue);

    await tester.tap(_poster('a'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(_poster('a'), findsOneWidget);
    expect(flight, findsNothing);
    expect(fade, findsNothing);
    await tester.tap(_poster('a'));
    await tester.pump();
    tester.view.physicalSize = const Size(1700, 1120);
    tester.view.devicePixelRatio = 2;
    await tester.pumpAndSettle();
    expect(flight, findsNothing);
    expect(cover(fade), findsNothing);
    expect(
      tester.widget<FractionalTranslation>(slide).translation,
      Offset.zero,
    );
    await tester.tap(find.text('返回游戏库'));
    await tester.pump();
    await tester.pump();
    expect(flight, findsNothing);
    await tester.pumpAndSettle();
    expect(
      (tester.widget<GridView>(find.byType(GridView)).gridDelegate
              as SliverGridDelegateWithFixedCrossAxisCount)
          .crossAxisCount,
      4,
    );

    tester.platformDispatcher.accessibilityFeaturesTestValue =
        const FakeAccessibilityFeatures(disableAnimations: true);
    addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
    await tester.pump();
    await tester.tap(_poster('a'));
    await tester.pump();
    expect(
      tester.widget<FractionalTranslation>(slide).translation,
      Offset.zero,
    );
    expect(tester.widget<Opacity>(fade).opacity, 1);
    await tester.tap(find.text('返回游戏库'));
    await tester.pumpAndSettle();
    expect(_posterFocus(tester, 'a').hasPrimaryFocus, isTrue);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  testWidgets('animates the visible part of a clipped last-row cover', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1180, 760);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final model = _WallFixtureModel(filler: 6);
    final artwork = _WallArtwork();
    final rows = model.snapshot!.rows;
    model.finishScan([...rows.where((row) => row.id != 'b'), rows[1]]);
    final posterImage = find.descendant(
      of: _poster('b'),
      matching: find.byType(Image),
    );
    await tester.runAsync(() async {
      await tester.pumpWidget(
        PatchHubApp(
          home: LibraryPage(model: model, artwork: artwork),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('全部游戏  8'));
      await tester.pumpAndSettle();
      await precacheImage(
        tester.widget<Image>(posterImage).image,
        tester.element(posterImage),
      );
    });
    await tester.pumpAndSettle();
    final grid = find.byType(GridView);
    final scroll = tester.widget<GridView>(grid).controller!;
    final cover = tester.getRect(posterImage);
    final visible = cover.intersect(tester.getRect(grid));
    expect(visible.height, inExclusiveRange(0, cover.height));

    final flight = find.byKey(const ValueKey('library-cover-flight'));
    Rect flightClip() {
      final clip = find
          .ancestor(
            of: flight,
            matching: find.byWidgetPredicate(
              (w) => w is ClipRect && w.clipper != null,
            ),
          )
          .first;
      return tester
          .widget<ClipRect>(clip)
          .clipper!
          .getClip(tester.getSize(clip));
    }

    await tester.tapAt(visible.center);
    await tester.pump();
    await tester.pump();
    await tester.pump();
    expect(find.text('返回游戏库'), findsOneWidget);
    expect(flight, findsOneWidget);
    expect(tester.getRect(flight), cover);
    expect(flightClip(), visible.shift(-cover.topLeft));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      flightClip().height / tester.getSize(flight).height,
      greaterThan(visible.height / cover.height),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('返回游戏库'));
    await tester.pump();
    await tester.pump();
    expect(flight, findsOneWidget);
    await tester.pump(const Duration(milliseconds: 250));
    expect(tester.getRect(flight).bottom, closeTo(cover.bottom, 1));
    expect(flightClip().bottom, closeTo(visible.height, 1));
    await tester.pumpAndSettle();
    expect(flight, findsNothing);
    expect(scroll.offset, 0);
    expect(_posterFocus(tester, 'b').hasPrimaryFocus, isTrue);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });

  for (final systemBrightness in Brightness.values) {
    testWidgets('theme mode icon updates with unchanged $systemBrightness', (
      tester,
    ) async {
      tester.platformDispatcher.platformBrightnessTestValue = systemBrightness;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      final client = FixtureClient();
      final model = AppModel(client);
      await tester.runAsync(model.initialize);
      await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
      await tester.pumpAndSettle();
      await tester.tap(find.text('查看全部游戏'));
      await tester.pumpAndSettle();
      final explicitMode = systemBrightness == Brightness.dark
          ? ThemeMode.dark
          : ThemeMode.light;
      for (final mode in [
        explicitMode,
        ThemeMode.system,
        explicitMode,
        ThemeMode.system,
      ]) {
        await tester.tap(find.byTooltip('外观'));
        await tester.pumpAndSettle();
        await tester.tap(
          find.byWidgetPredicate(
            (widget) =>
                widget is CheckedPopupMenuItem<ThemeMode> &&
                widget.value == mode,
          ),
        );
        await tester.pumpAndSettle();
        expect(
          tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
          mode,
        );
        expect(
          Theme.of(tester.element(find.byType(LibraryPage))).brightness,
          systemBrightness,
        );
        expect(
          find.byKey(const ValueKey('system-theme-icon')),
          mode == ThemeMode.system ? findsOneWidget : findsNothing,
        );
        if (mode != ThemeMode.system) {
          expect(
            find.byIcon(
              systemBrightness == Brightness.dark
                  ? Icons.dark_mode_outlined
                  : Icons.light_mode_outlined,
            ),
            findsOneWidget,
          );
        }
      }
      expect(find.text('未匹配游戏'), findsOneWidget);
      expect(client.scans, 1);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
      model.dispose();
    });
  }
  testWidgets('preserves the chosen filter after a failed refresh', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(850, 560);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final client = FixtureClient();
    final model = AppModel(client);
    await tester.runAsync(model.initialize);
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    expect(find.text('未匹配游戏'), findsNothing);
    await tester.tap(find.text('查看全部游戏'));
    await tester.pumpAndSettle();
    expect(find.text('未匹配游戏'), findsOneWidget);
    client.fail = true;
    await tester.tap(find.text('重新扫描游戏库'));
    await tester.pumpAndSettle();
    expect(find.text('未匹配游戏'), findsOneWidget);
    await tester.tap(find.text('查看原因'));
    await tester.pumpAndSettle();
    expect(find.textContaining('磁盘不可访问'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });
  testWidgets(
    'appearance follows system and switches without resetting library',
    (tester) async {
      await (FontLoader(
        'MaterialIcons',
      )..addFont(rootBundle.load('fonts/MaterialIcons-Regular.otf'))).load();
      tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      final client = FixtureClient();
      final model = AppModel(client);
      await tester.runAsync(model.initialize);
      final preview = GlobalKey();
      await tester.pumpWidget(
        RepaintBoundary(
          key: preview,
          child: PatchHubApp(home: LibraryPage(model: model)),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('查看全部游戏'));
      await tester.pumpAndSettle();
      Brightness brightness() =>
          Theme.of(tester.element(find.byType(LibraryPage))).brightness;
      expect(
        tester.widget<MaterialApp>(find.byType(MaterialApp)).themeMode,
        ThemeMode.system,
      );
      expect(brightness(), Brightness.light);
      expect(find.byKey(const ValueKey('system-theme-icon')), findsOneWidget);
      expect(
        tester.getSize(find.byKey(const ValueKey('system-theme-icon'))),
        const Size(20, 20),
      );
      final iconRect = tester.getRect(
        find.byKey(const ValueKey('system-theme-icon')),
      );
      await tester.runAsync(() async {
        final boundary =
            preview.currentContext!.findRenderObject()!
                as RenderRepaintBoundary;
        final image = await boundary.toImage();
        final bytes = (await image.toByteData(
          format: ui.ImageByteFormat.rawRgba,
        ))!;
        for (var half = 0; half < 2; half++) {
          var painted = 0;
          for (var y = iconRect.top.toInt(); y < iconRect.bottom.toInt(); y++) {
            for (
              var x = iconRect.left.toInt() + half * 10;
              x < iconRect.left.toInt() + (half + 1) * 10;
              x++
            ) {
              final offset = (y * image.width + x) * 4;
              if (bytes.getUint8(offset) < 200) painted++;
            }
          }
          expect(
            painted,
            greaterThan(5),
            reason: 'Both halves of the system theme icon must paint',
          );
        }
        image.dispose();
      });
      tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
      await tester.pumpAndSettle();
      expect(brightness(), Brightness.dark);
      Future<void> choose(String label) async {
        await tester.tap(find.byTooltip('外观'));
        await tester.pumpAndSettle();
        await tester.tap(
          find.ancestor(
            of: find.text(label),
            matching: find.byType(CheckedPopupMenuItem<ThemeMode>),
          ),
        );
        await tester.pumpAndSettle();
      }

      await choose('浅色');
      expect(brightness(), Brightness.light);
      expect(find.byIcon(Icons.light_mode_outlined), findsOneWidget);
      await choose('深色');
      expect(brightness(), Brightness.dark);
      expect(find.byIcon(Icons.dark_mode_outlined), findsOneWidget);
      tester.platformDispatcher.platformBrightnessTestValue = Brightness.light;
      await tester.pumpAndSettle();
      expect(brightness(), Brightness.dark);
      await choose('跟随系统');
      expect(brightness(), Brightness.light);
      expect(find.byKey(const ValueKey('system-theme-icon')), findsOneWidget);
      expect(find.text('未匹配游戏'), findsOneWidget);
      expect(client.scans, 1);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
      model.dispose();
    },
  );

  testWidgets('settings entry shows circular progress during source update', (
    tester,
  ) async {
    final client = _ControllableSourceClient();
    final model = AppModel(client);
    await tester.pumpWidget(PatchHubApp(home: LibraryPage(model: model)));
    await tester.pumpAndSettle();

    expect(find.text('设置'), findsOneWidget);
    expect(find.byIcon(Icons.settings_outlined), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);

    final task = model.startSource('update_source', {'source_id': 'fixture'});
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.pump();

    expect(model.sourceUpdating, isTrue);
    expect(find.text('订阅更新中'), findsOneWidget);
    expect(
      find.byKey(const ValueKey('settings-entry-updating')),
      findsOneWidget,
    );
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    expect(find.byTooltip('订阅源正在后台更新，点击打开设置'), findsOneWidget);

    await tester.tap(find.text('订阅更新中'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.pump();
    expect(find.text('返回游戏'), findsOneWidget);
    expect(find.byIcon(Icons.arrow_back), findsOneWidget);
    expect(find.text('订阅更新中'), findsNothing);

    await tester.tap(find.text('返回游戏'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.pump();
    expect(find.text('订阅更新中'), findsOneWidget);

    client.completeUpdate('fixture');
    await tester.runAsync(() => task.done);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 250));
    await tester.pump();

    expect(model.sourceUpdating, isFalse);
    expect(find.text('设置'), findsOneWidget);
    expect(find.byIcon(Icons.settings_outlined), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    expect(tester.takeException(), isNull);

    await tester.pumpWidget(const SizedBox.shrink());
    model.dispose();
  });
}

Finder _poster(String instance) => find.byKey(ValueKey(instance));

FocusNode _posterFocus(WidgetTester tester, String id) => tester
    .widget<InkWell>(
      find.descendant(of: _poster(id), matching: find.byType(InkWell)),
    )
    .focusNode!;

class _WallArtwork extends SteamArtworkStore {
  final _result = Future.value(
    SteamArtwork(cover: File('assets/branding/logo.png').absolute.path),
  );

  @override
  Future<SteamArtwork> load(int appid) => _result;
}

class _WallFixtureModel extends AppModel {
  _WallFixtureModel({int filler = 0}) : super(FixtureClient()) {
    final cases = jsonDecode(
      File('../../packages/contracts/fixtures/v5/cases.json')
          .readAsStringSync(),
    );
    final scan =
        (cases['responses'] as List).firstWhere(
              (c) => c['name'] == 'scan-success',
            )['response']['result']
            as Map<String, dynamic>;
    final original = (scan['installs'] as List).first as Map<String, dynamic>;
    Map<String, dynamic> row(
      String id,
      int appid,
      String name, {
      bool paired = false,
      bool installed = false,
    }) => {
      ...original,
      'game': <String, dynamic>{
        ...original['game'],
        'instance_id': id,
        'appid': appid,
        'name': paired ? 'Original name' : name,
        'localized_name': name,
        'library_path': 'F:\\Library-$id',
      },
      'patch_installed': installed,
      if (!paired) 'patches': <Map<String, dynamic>>[],
    };
    snapshot = ScanSnapshot({
      ...scan,
      'installs': [
        row('a', 42, '测试游戏', paired: true, installed: true),
        row('b', 42, '测试游戏', paired: true),
        for (var i = 0; i < filler; i++) row('extra-$i', 100 + i, '其他游戏 $i'),
      ],
    });
  }

  @override
  Future<void> initialize() async {}

  void remove(String id) =>
      finishScan(snapshot!.rows.where((row) => row.id != id));

  void finishScan(Iterable<GameRow> rows) {
    scanning = false;
    snapshot = ScanSnapshot({
      'installs': [for (final row in rows) row.value],
      'diagnostics': [],
      'pending_match_instances': [],
    });
    notifyListeners();
  }
}

class _ControllableSourceClient extends FixtureClient {
  final _pending = <_FakeTaskProcess>[];

  @override
  Future<Process> startProcess(String channel) async {
    final process = _FakeTaskProcess();
    _pending.add(process);
    return process;
  }

  void completeUpdate(String sourceId) {
    final process = _pending.removeAt(0);
    process.complete({
      'protocol_version': 5,
      'request_id': process.requestId ?? '1',
      'ok': true,
      'result': {
        'source_id': sourceId,
        'settings_revision': 1,
        'status': 'cached',
        'revision': 1,
        'complete': true,
        'affected_appids': <int>[],
      },
    });
  }
}

class _FakeTaskProcess implements Process {
  _FakeTaskProcess() {
    _stdinController.stream.transform(utf8.decoder).listen((chunk) {
      for (final line in chunk.split('\n')) {
        final trimmed = line.trim();
        if (!trimmed.startsWith('{')) continue;
        final decoded = jsonDecode(trimmed);
        if (decoded is Map<String, dynamic> &&
            decoded['request_id'] is String) {
          requestId ??= decoded['request_id'] as String;
        }
      }
    });
  }

  final _stdout = StreamController<List<int>>();
  final _stderr = StreamController<List<int>>();
  final _stdinController = StreamController<List<int>>();
  final _exitCode = Completer<int>();
  String? requestId;

  @override
  Future<int> get exitCode => _exitCode.future;

  @override
  Stream<List<int>> get stdout => _stdout.stream;

  @override
  Stream<List<int>> get stderr => _stderr.stream;

  @override
  late final IOSink stdin = IOSink(_stdinController.sink);

  void complete(Map<String, Object?> response) {
    _stdout.add(utf8.encode('${jsonEncode(response)}\n'));
    _stdout.close();
    _stderr.close();
    _exitCode.complete(0);
  }

  @override
  int get pid => 1;

  @override
  bool kill([ProcessSignal signal = ProcessSignal.sigterm]) => true;
}
