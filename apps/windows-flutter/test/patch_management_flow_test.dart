import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/desktop_services.dart';

import 'support/test_harness.dart';

class _SpyDesktop extends DesktopServices {
  Uri? openedUri;
  String? openedDir;
  @override
  Future<void> openSource(Uri url) async => openedUri = url;
  @override
  Future<void> openGameDirectory(String path) async => openedDir = path;
}

void main() {
  useChineseStrings();
  testWidgets('preview read, open source URL, open directory, and mirror switching', (tester) async {
    final client = StubCoreClient(
      onCall: (m, args) {
        if (m == 'preview') {
          return {
            'blockers': ['dlc_unknown'],
            'changes': [{'path': 'game/patch.dat', 'action': 'overwrite'}],
            'diagnostics': [{'message': 'diag-1'}],
          };
        }
        return makeScan();
      },
    );
    final rowMap = makeRow(
      patches: [
        makePatch(selectionId: 'sel-1', downloadLabel: '镜像一', downloadUrl: 'https://cdn.example/a.zip'),
        makePatch(selectionId: 'sel-2', downloadLabel: '镜像二', downloadUrl: 'https://cdn.example/b.zip'),
      ],
      discovery: {
        'status': 'publisher_match',
        'candidates': [makeCandidate()],
      },
    );
    final desktop = _SpyDesktop();
    final model = StaticAppModel(rows: [rowMap], sources: [makeSource()], client: client);
    String? chosenMirror;

    await pumpPatch(tester, model, desktop: desktop, onMirror: (value) => chosenMirror = value);

    await tester.tap(find.text('来源网页'));
    await tester.pump();
    expect(desktop.openedUri.toString(), 'https://example.com/game');

    await tester.tap(find.text('打开游戏目录'));
    await tester.pump();
    expect(desktop.openedDir, model.snapshot!.rows.single.game['install_path']);

    // Switch mirror
    await tester.tapAndSettle(find.byKey(const ValueKey('desktop-select-field')));
    await tester.tapAndSettle(find.textContaining('镜像二'));
    expect(chosenMirror, 'sel-2');

    // Technical details + preview
    final list = find.byType(ListView).first;
    await tester.drag(list, const Offset(0, -400));
    await tester.pumpAndSettle();
    await tester.tapAndSettle(find.text('文件与技术详情'));
    await tester.drag(list, const Offset(0, -400));
    await tester.pumpAndSettle();
    await tester.tapAndSettle(find.text('查看文件变更（可选，只读）'));
    await tester.drag(list, const Offset(0, -400));
    await tester.pumpAndSettle();
    expect(find.text('game/patch.dat'), findsOneWidget);
    expect(find.text('diag-1'), findsOneWidget);
    model.dispose();
  });

  testWidgets('manual download URL validates HTTP(S) scheme', (tester) async {
    final rowMap = makeRow(
      discovery: {
        'status': 'fallback_match',
        'candidates': [makeCandidate()],
      },
    );
    final model = StaticAppModel(rows: [rowMap], sources: [makeSource()]);
    await pumpPatch(tester, model);
    expect(tester.widget<FilledButton>(find.widgetWithText(FilledButton, '下载并安装')).onPressed, isNull);
    await tester.enterText(find.byType(TextField), 'ftp://bad.example/file.zip');
    await tester.pump();
    expect(find.text('请输入完整的 HTTP(S) 下载链接'), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'https://cdn.example/file.zip');
    await tester.pump();
    expect(tester.widget<FilledButton>(find.widgetWithText(FilledButton, '下载并安装')).onPressed, isNotNull);
    model.dispose();
  });
}
