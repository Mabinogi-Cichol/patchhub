import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/steam_artwork.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/library_page.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

import 'support/test_harness.dart';

class _WallModel extends StaticAppModel {
  _WallModel({int filler = 0})
    : super(
        rows: [
          makeRow(
            id: 'a',
            appid: 42,
            name: 'Original name',
            localizedName: '测试游戏',
            libraryPath: r'\\?\F:\Library-a',
            patchInstalled: true,
            patches: [makePatch(name: '补丁 A')],
          ),
          makeRow(
            id: 'b',
            appid: 42,
            name: 'Original name',
            localizedName: '测试游戏',
            libraryPath: r'\\?\F:\Library-b',
            patches: [makePatch(name: '补丁 B')],
          ),
          for (var i = 0; i < filler; i++)
            makeRow(
              id: 'extra-$i',
              appid: 100 + i,
              name: 'Other $i',
              localizedName: '其他游戏 $i',
              libraryPath: r'\\?\F:\Library-extra-' '$i',
            ),
        ],
      );

  bool fakeUpdating = false;
  @override
  bool get sourceUpdating => fakeUpdating || super.sourceUpdating;

  void finishScan(List<Map<String, dynamic>> rows) {
    scanning = false;
    snapshot = ScanSnapshot(makeScan(rows: rows));
    notifyListeners();
  }
}

Finder _poster(String id) => find.byKey(ValueKey(id));
FocusNode _posterFocus(WidgetTester tester, String id) =>
    tester.widget<InkWell>(find.descendant(of: _poster(id), matching: find.byType(InkWell))).focusNode!;

Future<void> _unmount(WidgetTester tester, AppModel model) async {
  await tester.pumpWidget(const SizedBox.shrink());
  model.dispose();
}

void main() {
  useChineseStrings();
  testWidgets('shows scan progress, empty library, and read error banner', (tester) async {
    final model = _WallModel()
      ..snapshot = null
      ..scanning = true;
    await pumpApp(tester, LibraryPage(model: model), settle: false);
    expect(find.text('正在扫描游戏库'), findsOneWidget);
    expect(tester.widget<OutlinedButton>(find.widgetWithText(OutlinedButton, '正在扫描')).onPressed, isNull);

    model.finishScan([]);
    await tester.pumpAndSettle();
    expect(find.text('未发现已安装游戏'), findsOneWidget);
    expect(tester.widget<OutlinedButton>(find.widgetWithText(OutlinedButton, '重新扫描游戏库')).onPressed, isNotNull);

    model.error = const CoreError('scan_failed', '磁盘不可访问');
    model.notifyListeners();
    await tester.pumpAndSettle();
    expect(find.text('游戏库读取失败'), findsOneWidget);
    await tester.tapAndSettle(find.text('查看原因'));
    expect(find.text('读取与刷新详情'), findsOneWidget);
    expect(find.textContaining('磁盘不可访问'), findsOneWidget);
    await tester.tapAndSettle(find.text('关闭'));
    await _unmount(tester, model);
  });

  testWidgets('wall searches by original name, localized name, AppID and filters', (tester) async {
    final model = _WallModel(filler: 4);
    await pumpApp(tester, LibraryPage(model: model));
    expect(find.text('游戏库'), findsOneWidget);
    expect(find.text('全部游戏  6'), findsOneWidget);
    expect(find.text('已安装补丁  1'), findsOneWidget);
    expect(find.text(r'F:\Library-a'), findsOneWidget);
    expect(find.text(r'F:\Library-b'), findsOneWidget);

    final search = find.byType(TextField).first;
    for (final q in ['Original name', '测试游戏', '42']) {
      await tester.enterText(search, q);
      await tester.pumpAndSettle();
      expect(find.text('全部游戏  2'), findsOneWidget);
      expect(_poster('a'), findsOneWidget);
      expect(_poster('b'), findsOneWidget);
    }
    await tester.tapAndSettle(find.text('已安装补丁  1'));
    expect(_poster('a'), findsOneWidget);
    expect(_poster('b'), findsNothing);

    await tester.enterText(search, '不存在');
    await tester.pumpAndSettle();
    expect(find.text('没有符合条件的游戏'), findsOneWidget);
    await tester.tapAndSettle(find.text('清除搜索'));
    expect(_poster('a'), findsOneWidget);
    await _unmount(tester, model);
  });

  testWidgets('wall and sidebar share filter order, icons and selection', (tester) async {
    final model = _WallModel(filler: 1);
    await pumpApp(tester, LibraryPage(model: model));
    const filters = {
      GameFilter.matched: Icons.science_outlined,
      GameFilter.installed: Icons.task_alt,
      GameFilter.all: Icons.grid_view_rounded,
      GameFilter.attention: Icons.error_outline,
    };
    Finder cat(GameFilter f) => find.byKey(ValueKey(f));
    expect(
      [for (final c in tester.widgetList<ChoiceChip>(find.byType(ChoiceChip))) (c.key as ValueKey<GameFilter>).value],
      filters.keys,
    );
    expect(tester.widget<ChoiceChip>(cat(GameFilter.matched)).selected, isTrue);

    await tester.tapAndSettle(cat(GameFilter.all));
    await tester.tapAndSettle(_poster('a'));
    expect(find.text('其他游戏 0'), findsOneWidget);
    await tester.enterText(find.byType(TextField).first, '42');
    await tester.pumpAndSettle();
    await tester.tapAndSettle(cat(GameFilter.installed));
    await tester.tapAndSettle(find.text('返回游戏库'));
    expect(tester.widget<ChoiceChip>(cat(GameFilter.installed)).selected, isTrue);
    expect(_poster('a'), findsOneWidget);
    expect(_poster('b'), findsNothing);
    await _unmount(tester, model);
  });

  testWidgets('restores scroll offset, focus after settings and Escape, respects IME', (tester) async {
    final model = _WallModel(filler: 25);
    await pumpApp(tester, LibraryPage(model: model));
    await tester.tapAndSettle(find.text('全部游戏  27'));
    final grid = tester.widget<GridView>(find.byType(GridView));
    expect((grid.gridDelegate as SliverGridDelegateWithFixedCrossAxisCount).crossAxisCount, 6);
    grid.controller!.jumpTo(450);
    await tester.pumpAndSettle();

    final entryFocus = _posterFocus(tester, 'extra-6')..requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pumpAndSettle();
    final back = find.widgetWithText(TextButton, '返回游戏库');
    expect(tester.widget<TextButton>(back).focusNode!.hasPrimaryFocus, isTrue);

    await tester.tapAndSettle(find.widgetWithText(TextButton, '设置'));
    expect(back, findsNothing);
    await tester.tapAndSettle(find.widgetWithText(TextButton, '返回游戏'));
    expect(back, findsOneWidget);

    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(grid.controller!.offset, 450);
    expect(entryFocus.hasPrimaryFocus, isTrue);

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).first, '测试游戏');
    await tester.pumpAndSettle();
    final edit = tester.widget<EditableText>(find.byType(EditableText).first);
    edit.controller.value = edit.controller.value.copyWith(composing: const TextRange(start: 0, end: 2));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(back, findsOneWidget);
    await _unmount(tester, model);
  });

  testWidgets('theme mode menu, settings updating pill, removed game return, and cover flight', (tester) async {
    final dir = tempTestDir('art-');
    final png = base64Decode('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==');
    final coverFile = File('${dir.path}/appcache/librarycache/42/library_600x900.png')
      ..createSync(recursive: true)
      ..writeAsBytesSync(png);
    final artwork = SteamArtworkStore(context: () async => {'root': dir.path, 'activeUser': 0});
    final model = _WallModel(filler: 1);
    await pumpApp(tester, LibraryPage(model: model, artwork: artwork));

    // Theme mode switching
    expect(find.byKey(const ValueKey('system-theme-icon')), findsOneWidget);
    await tester.tapAndSettle(find.byTooltip('外观'));
    await tester.tapAndSettle(find.widgetWithText(CheckedPopupMenuItem<ThemeMode>, '深色'));
    expect(PatchHubApp.themeModeOf(tester.element(find.byType(LibraryPage))), ThemeMode.dark);

    // Settings updating indicator
    model.fakeUpdating = true;
    model.notifyListeners();
    await tester.pump();
    expect(find.byKey(const ValueKey('settings-entry-updating')), findsOneWidget);
    expect(find.text('订阅更新中'), findsOneWidget);
    model.fakeUpdating = false;
    model.notifyListeners();
    await tester.pumpAndSettle();

    // Open game with artwork flight
    expect(coverFile.existsSync(), isTrue);
    await tester.tap(_poster('a'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 120));
    expect(find.byKey(const ValueKey('library-sidebar-slide')), findsOneWidget);
    await tester.pumpAndSettle();

    // Removing selected game returns to overview with SnackBar
    model.finishScan([makeRow(id: 'b', appid: 42, name: 'Original name', localizedName: '测试游戏', patches: [makePatch()])]);
    await tester.pumpAndSettle();
    expect(find.text('该游戏已不在当前游戏库'), findsOneWidget);
    expect(_poster('b'), findsOneWidget);
    await _unmount(tester, model);
  });
}
