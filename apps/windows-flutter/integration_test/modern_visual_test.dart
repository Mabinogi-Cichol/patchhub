import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/app_lifecycle.dart';
import 'package:patchhub_windows/host/app_update.dart';
import 'package:patchhub_windows/host/steam_artwork.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/app_update_panel.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:patchhub_windows/presentation/game_artwork.dart';
import 'package:window_manager/window_manager.dart';

import '../test/support/test_harness.dart';

class _CloseObserver extends AppLifecycle {
  _CloseObserver({super.tasks});
  final completed = Completer<void>();
  @override
  Future<void> finishExit() async => completed.complete();
}

class _VisualCover extends SteamArtworkStore {
  final _artwork = Future.value(SteamArtwork(
    cover: File('../../docs/features/remote-web-vue/ux-assets/1145360.webp').absolute.path,
  ));

  @override
  Future<SteamArtwork> load(int appid) => _artwork;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const dataPath = String.fromEnvironment('PATCHHUB_VISUAL_DATA');
  const outputPath = String.fromEnvironment('PATCHHUB_VISUAL_OUTPUT');
  const appid = int.fromEnvironment('PATCHHUB_VISUAL_APPID', defaultValue: 42);

  testWidgets('native art, responsive pages and caption close use the real Windows host', (tester) async {
    tester.testTextInput.register();
    addTearDown(tester.testTextInput.unregister);
    await windowManager.ensureInitialized();
    await windowManager.setTitleBarStyle(TitleBarStyle.hidden, windowButtonVisibility: false);
    await windowManager.setMinimumSize(const Size(850, 560));

    final Map<String, dynamic> data = dataPath.isNotEmpty
        ? jsonDecode(File(dataPath).readAsStringSync()) as Map<String, dynamic>
        : {
            'scan': (jsonDecode(File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync())['responses']
                    as List)
                .firstWhere((c) => c['name'] == 'scan-success')['response']['result'],
            'sources': <dynamic>[],
            'transactions': <dynamic>[],
          };
    final output = outputPath.isEmpty ? null : (Directory(outputPath)..createSync(recursive: true));
    final dir = tempTestDir('modern-visual-');
    final sources = (data['sources'] as List).cast<Map<String, dynamic>>();
    final model = StaticAppModel(
      sources: sources,
      transactions: (data['transactions'] as List).cast<Map<String, dynamic>>(),
      client: StubCoreClient(onCall: (method, _) => switch (method) {
        'list_game_sources' => [for (final source in sources) {...source, 'subscribed': true}],
        _ => throw StateError('Visual acceptance does not permit $method'),
      }),
    )..snapshot = ScanSnapshot(data['scan'] as Map<String, dynamic>);
    final row = model.snapshot!.rows.firstWhere((row) => row.game['appid'] == appid);
    if (dataPath.isEmpty) {
      row.game['install_path'] = r'\\?\F:\Steam Library\steamapps\common\'
          '用于排版验收的中文游戏目录${List.filled(4, 'LongDirectoryName').join()}';
      row.game['library_path'] = r'\\?\F:\Steam Library\用于排版验收的游戏库';
    }
    final lifecycle = _CloseObserver(tasks: model.tasks);
    final update = AppUpdate(
      directory: dir,
      current: '0.3.0',
      stateFile: File('${dir.path}/state.json'),
      checkRelease: () async => {'state': 'up_to_date', 'current': '0.3.0'},
    );
    final key = GlobalKey();
    Map<String, dynamic>? location;
    final art = SteamArtworkStore(context: () async => location =
        await const MethodChannel('patchhub/desktop').invokeMapMethod<String, dynamic>('steamArtworkContext'));
    final artwork = await art.load(appid);
    if (dataPath.isNotEmpty) {
      expect(artwork.hero, isNotNull);
      expect(artwork.cover, isNotNull);
    }
    if (output != null) {
      await File('${output.path}/artwork-context.json').writeAsString(jsonEncode({
        'steamRootFound': location?['root'] != null, 'hero': artwork.hero, 'cover': artwork.cover,
        'thumbnail': artwork.thumbnail, 'diagnostics': artwork.diagnostics,
      }));
    }
    final visualArtwork = artwork.cover == null ? _VisualCover() : art;
    final metrics = <Map<String, Object?>>[];

    for (final (size, dark) in [
      for (final dark in [true, false])
        for (final size in const [Size(1440, 900), Size(1382, 1169), Size(1180, 760), Size(850, 560)])
          (size, dark),
    ]) {
      await windowManager.setSize(size);
      await windowManager.show();
      final scale = size.width == 850 ? 1.5 : 1.0;
      await tester.pumpWidget(
        RepaintBoundary(
          key: key,
          child: PatchHubApp(
            onClose: lifecycle.onWindowClose,
            home: AppUpdatePanel(
              update: update,
              lifecycle: lifecycle,
              child: Builder(builder: (context) => MediaQuery(
                data: MediaQuery.of(context).copyWith(textScaler: TextScaler.linear(scale), disableAnimations: false),
                child: LibraryPage(model: model, artwork: visualArtwork),
              )),
            ),
          ),
        ),
      );
      PatchHubApp.setThemeMode(tester.element(find.byType(LibraryPage)), dark ? ThemeMode.dark : ThemeMode.light);
      await tester.pumpAndSettle();
      final search = find.byType(TextField).first;
      await tester.enterText(search, '$appid');
      await tester.pumpAndSettle();

      Future<void> capture(String page) async {
        final context = tester.element(find.byType(LibraryPage));
        for (final image in tester.widgetList<Image>(find.byType(Image))) {
          await precacheImage(image.image, context);
        }
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        final boundary = key.currentContext!.findRenderObject() as RenderRepaintBoundary;
        final theme = dark ? 'dark' : 'light';
        metrics.add({
          'theme': theme, 'width': boundary.size.width, 'height': boundary.size.height,
          'pixelRatio': View.of(context).devicePixelRatio, 'textScale': scale, 'page': page,
        });
        if (output != null) await capturePng(key, File('${output.path}/$theme-${size.width.toInt()}-$page.png'));
      }

      final checkGrid = size.width == 1180 || size.width == 850;
      final flightExpected = size.width == 1180 ? findsOneWidget : findsNothing;
      if (checkGrid) {
        final delegate = tester.widget<GridView>(find.byType(GridView)).gridDelegate
            as SliverGridDelegateWithFixedCrossAxisCount;
        expect(delegate.crossAxisCount, size.width == 1180 ? 6 : 4);
      }
      await capture('library');
      final poster = find.byKey(ValueKey(row.id));
      final flight = find.byKey(const ValueKey('library-cover-flight'));
      final fade = find.byKey(const ValueKey('library-detail-fade'));
      final slide = find.byKey(const ValueKey('library-sidebar-slide'));
      final back = find.widgetWithText(TextButton, '返回游戏库');
      await tester.tap(poster);
      await tester.pump();
      final bounds = tester.getRect(fade);
      expect(tester.widget<FractionalTranslation>(slide).translation.dx, lessThan(0));
      if (checkGrid) {
        await tester.pump();
        await tester.pump();
        expect(flight, flightExpected);
      }
      await tester.pumpAndSettle();
      expect(tester.getRect(fade), bounds);
      expect(flight, findsNothing);
      expect(tester.getRect(back).bottom, lessThan(tester.getRect(search).top));
      if (checkGrid) {
        expect(find.byWidgetPredicate((item) => item is GameArtwork && item.kind == ArtworkKind.cover), flightExpected);
        await tester.tap(back);
        await tester.pump();
        await tester.pump();
        expect(flight, flightExpected);
        await tester.pumpAndSettle();
        expect(fade, findsNothing);
        expect(poster.hitTestable(), findsOneWidget);
        await tester.tapAndSettle(poster);
      }
      await tester.enterText(search, '');
      await tester.pumpAndSettle();
      expect(find.text('概览'), findsNothing);
      await capture('management');
      for (final (label, page, detail) in const [
        ('更多游戏信息', 'management-game-info', 'game-library-path'),
        ('文件与技术详情', 'patch-expanded', 'release-details'),
      ]) {
        final tile = find.widgetWithText(ExpansionTile, label);
        await tester.ensureVisible(tile);
        await tester.pumpAndSettle();
        await tester.tapAndSettle(find.descendant(of: tile, matching: find.text(label)));
        if (detail == 'game-library-path') {
          expect(find.text('安装路径：'), findsOneWidget);
          final path = find.byKey(ValueKey(detail));
          expect(path, findsOneWidget);
          await Scrollable.ensureVisible(tester.element(path), alignment: 1);
          await tester.pumpAndSettle();
          expect(tester.getRect(path).bottom, lessThanOrEqualTo(
            tester.getRect(find.byKey(const ValueKey('patch-floating-actions'))).top,
          ));
        } else {
          await tester.ensureVisible(find.byKey(PageStorageKey(detail)));
        }
        await capture(page);
        if (page == 'management-game-info') await capture('patch');
      }
      if (size.width == 1180) {
        for (final (label, page) in const [('操作记录', 'records'), ('游戏订阅', 'subscriptions'), ('设置', 'sources')]) {
          await tester.tap(find.text(label));
          await capture(page);
        }
        await tester.tapAndSettle(find.text('返回游戏'));
        for (final maximized in [true, false]) {
          await tester.tapAndSettle(find.byTooltip('最大化或还原'));
          expect(await windowManager.isMaximized(), maximized);
        }
      }
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpAndSettle();
    }

    await lifecycle.initialize();
    await windowManager.setSize(const Size(1180, 760));
    await tester.pumpWidget(PatchHubApp(
      home: AppUpdatePanel(update: update, lifecycle: lifecycle, child: LibraryPage(model: model)),
    ));
    await tester.pumpAndSettle();
    await tester.tapAndSettle(find.widgetWithText(TextButton, '设置'));
    await tester.tapAndSettle(find.widgetWithText(ListTile, '关于'));
    final before = tester.getRect(find.byType(LibraryPage));
    await tester.tapAndSettle(find.text('检查更新'));
    expect(find.text('当前已是最新正式版'), findsOneWidget);
    expect(tester.getRect(find.byType(LibraryPage)), before);
    expect(find.byKey(const ValueKey('app-update-banner')), findsNothing);
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(PatchHubApp(onClose: lifecycle.onWindowClose, home: LibraryPage(model: model)));
    await tester.pumpAndSettle();
    final clock = Stopwatch()..start();
    await tester.tap(find.byTooltip('关闭'));
    await lifecycle.completed.future;
    clock.stop();
    await windowManager.setPreventClose(false);
    await tester.pumpWidget(const SizedBox.shrink());
    lifecycle.dispose();
    model.dispose();
    update.dispose();
    if (output != null) {
      await File('${output.path}/metrics.json').writeAsString(jsonEncode(metrics));
      await File('${output.path}/result.json').writeAsString(jsonEncode({
        'passed': true, 'screenshots': metrics.length, 'caption_close_dispatch_ms': clock.elapsedMilliseconds,
      }));
    }
  });
}
