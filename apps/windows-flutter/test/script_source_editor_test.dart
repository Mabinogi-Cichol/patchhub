import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/script_source_editor.dart';
import 'package:patchhub_windows/pages/source_pages.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  testWidgets('copy AI prompt button loads prompt and copies it to clipboard', (tester) async {
    String? copied;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') copied = (call.arguments as Map)['text'] as String?;
        return null;
      },
    );
    addTearDown(() => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, null));

    await pumpApp(
      tester,
      ScriptSourceEditor(
        onLoadPrompt: () async => 'LUA_PROMPT_CONTENT',
        onSave: (_) async {},
      ),
    );
    await tester.tapAndSettle(find.byKey(const ValueKey('script-copy-prompt')));
    expect(copied, 'LUA_PROMPT_CONTENT');
    expect(find.text('AI 提示词已复制，请粘贴发送给你的 AI 助手。'), findsOneWidget);
  });

  for (final brightness in Brightness.values) {
    testWidgets('failed import retains large Lua draft in $brightness', (tester) async {
      await pumpApp(
        tester,
        Theme(
          data: ThemeData(brightness: brightness),
          child: ScriptSourceEditor(
            onSave: (_) async => throw const CoreError('invalid_script', '缺少 meta'),
          ),
        ),
      );
      final draft = List.generate(40, (i) => '-- line $i').join('\n');
      await tester.enterText(find.byKey(const ValueKey('script-code')), draft);
      await tester.tapAndSettle(find.text('保存并导入'));
      expect(find.textContaining('缺少 meta'), findsOneWidget);
      expect(tester.widget<TextField>(find.byKey(const ValueKey('script-code'))).controller!.text, draft);
    });
  }

  testWidgets('builtin sources are read-only, custom sources can be edited/imported/deleted', (tester) async {
    var revision = 2;
    var sources = [
      makeSource(
        id: 'builtin_src',
        name: '内置源',
        origin: 'builtin',
        script: {'api_version': 1},
        pageHosts: const ['builtin.example'],
        downloadHosts: const ['dl.builtin.example'],
      ),
      makeSource(
        id: 'custom_src',
        name: '自定义源',
        origin: 'custom',
        script: {'api_version': 1},
        pageHosts: const ['custom.example'],
        downloadHosts: const ['dl.custom.example'],
      ),
    ];
    final client = StubCoreClient(
      onCall: (method, args) {
        switch (method) {
          case 'list_sources':
            return makeSourcesResponse(sources: sources, revision: revision);
          case 'get_script_source':
            final id = args['source_id'] as String;
            final s = sources.firstWhere((e) => e['id'] == id);
            return {
              'source_id': id,
              'name': s['name'],
              'api_version': 1,
              'code': 'return { meta = { id = "$id" } }',
              'rule': s,
            };
          case 'get_script_source_prompt':
            return {'prompt': 'PROMPT_TEXT'};
          case 'import_script_source':
            final id = args['source_id'] as String? ?? 'imported_fallback';
            final role = args['source_id'] == null ? 'fallback_indexer' : 'publisher';
            final rule = makeSource(id: id, name: args['source_id'] == null ? id : '自定义源', origin: 'custom', role: role, script: {'api_version': 1});
            sources = [...sources.where((e) => e['id'] != id), rule];
            return {'settings_revision': ++revision, 'rule': rule};
          case 'remove_source':
            sources = sources.where((e) => e['id'] != args['source_id']).toList();
            return {'settings_revision': ++revision};
          case 'project_instances':
            return {'settings_revision': revision, 'instances': []};
          default:
            return makeScan();
        }
      },
    );
    final model = AppModel(client)
      ..snapshot = ScanSnapshot(makeScan())
      ..sources = sources;
    await pumpApp(tester, Scaffold(body: GlobalSourcesPage(model: model)));

    // Builtin read-only script view
    final builtinTile = find.widgetWithText(ListTile, '内置源');
    await tester.tapAndSettle(builtinTile);
    await tester.tapAndSettle(find.byKey(const PageStorageKey('source:builtin_src:view-script')));
    expect(find.text('查看脚本：builtin_src'), findsOneWidget);
    expect(find.text('复制 Lua 源码'), findsOneWidget);
    expect(find.text('保存并导入'), findsNothing);
    await tester.tapAndSettle(find.text('关闭'));
    await tester.tapAndSettle(builtinTile);

    // Import fallback script does not start initial update
    await tester.tapAndSettle(find.text('导入脚本来源'));
    await tester.enterText(find.byKey(const ValueKey('script-code')), 'return {}');
    await tester.tapAndSettle(find.text('保存并导入'));
    expect(find.text('脚本已保存，尚未执行。请更新来源或重新匹配游戏。'), findsOneWidget);
    expect(model.tasks.sources, isEmpty);

    // Edit and delete custom source
    await tester.tapAndSettle(find.widgetWithText(ListTile, '自定义源'));
    await tester.tapAndSettle(find.text('编辑脚本'));
    expect(find.text('编辑脚本：custom_src'), findsOneWidget);
    await tester.tapAndSettle(find.text('保存并替换 custom_src'));

    await tester.tapAndSettle(find.byKey(const PageStorageKey('source:custom_src:remove')));
    await tester.tapAndSettle(find.text('删除'));
    expect(client.calls.any((c) => c.$1 == 'remove_source' && c.$2['source_id'] == 'custom_src'), isTrue);
    model.dispose();
  });
}
