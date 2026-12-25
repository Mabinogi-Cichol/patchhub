import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/app.dart';
import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/host/desktop_services.dart';
import 'package:patchhub_windows/host/source_browser.dart';
import 'package:patchhub_windows/i18n/app_i18n.dart';
import 'package:patchhub_windows/models/app_model.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/pages/patch_management_page.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

typedef CallHandler = FutureOr<Object?> Function(String method, Map<String, Object?> args);

void useChineseStrings() {
  setUp(() => AppI18n.current = AppI18n()..setPreference('zh-CN'));
  tearDown(() => AppI18n.current = AppI18n());
}

class FixtureCorePaths extends CorePaths {
  FixtureCorePaths({required super.binary, required super.stateDirectory, required this.roots});
  final List<String> roots;

  @override
  Map<String, Object?> get host => {...super.host, 'roots': roots};
}

class StubCoreClient extends CoreClient {
  StubCoreClient({
    this.onCall,
    this.onStartProcess,
    this.onOpenBrowser,
    String stateDirectory = '',
    String binary = '',
  }) : super(CorePaths(binary: binary, stateDirectory: stateDirectory), const WireProtocol());

  CallHandler? onCall;
  Future<Process> Function(String channel)? onStartProcess;
  SourceBrowserSession Function(Future<void> cancelled)? onOpenBrowser;
  final List<(String method, Map<String, Object?> args)> calls = [];

  @override
  Future<Map<String, dynamic>> capabilities() async => {};

  @override
  Future<Process> startProcess(String channel) =>
      onStartProcess != null ? onStartProcess!(channel) : super.startProcess(channel);

  @override
  SourceBrowserSession openSourceBrowser(Future<void> cancelled) =>
      onOpenBrowser != null ? onOpenBrowser!(cancelled) : super.openSourceBrowser(cancelled);

  @override
  Future<Object?> call(String method, [Map<String, Object?> args = const {}]) async {
    calls.add((method, args));
    if (onCall != null) return await onCall!(method, args);
    return switch (method) {
      'list_sources' => makeSourcesResponse(),
      'list_transactions' => <Map<String, dynamic>>[],
      'scan' => makeScan(),
      _ => <String, dynamic>{},
    };
  }
}

Map<String, dynamic> makeSourcesResponse({
  List<Map<String, dynamic>> sources = const [],
  int revision = 1,
  List<Map<String, dynamic>> onOpen = const [],
  List<Map<String, dynamic>> periodic = const [],
}) => {
  'settings_revision': revision,
  'automatic_updates': {'on_open': onOpen, 'periodic': periodic},
  'sources': sources,
};

Map<String, dynamic> makeSource({
  String id = 'src',
  String name = '测试来源',
  String role = 'publisher',
  String origin = 'builtin',
  bool enabled = true,
  String status = 'source_refreshed',
  int revision = 1,
  List<String> pageHosts = const ['example.com'],
  List<String> downloadHosts = const ['cdn.example.com'],
  Map<String, dynamic>? script,
}) => {
  'id': id, 'name': name, 'role': role, 'origin': origin, 'enabled': enabled,
  'status': status, 'interval_hours': 24, 'entry_count': 10,
  'complete': true, 'revision': revision, 'checked_at': 1700000000,
  'cached_at': 1700000000, 'next_due_at': null, 'pages': const ['https://example.com/patches'],
  'page_hosts': pageHosts, 'download_hosts': downloadHosts, 'script': ?script,
};

Map<String, dynamic> makePatch({
  String releaseId = 'rel-1',
  String? selectionId = 'sel-1',
  String name = '官方补丁',
  String sourceId = 'src',
  String? candidateId = 'cand-1',
  String? downloadUrl = 'https://cdn.example.com/patch.zip',
  String? downloadLabel = '官方直链',
  String supportLevel = 'publisher_zip',
  bool available = true,
  List<Map<String, dynamic>> blockers = const [],
}) => {
  'release_id': releaseId, 'selection_id': selectionId, 'name': name, 'source_id': sourceId,
  'candidate_id': candidateId, 'download_url': downloadUrl, 'download_label': downloadLabel,
  'source_page': 'https://example.com/game', 'compatibility': 'verified', 'support_level': supportLevel,
  'blockers': blockers,
  'actions': {
    'automatic': {'available': available, 'blockers': blockers},
    'overwrite': {'available': available, 'blockers': blockers},
    'primary': {'operation': 'install', 'label': 'install', 'available': available},
  },
};

Map<String, dynamic> makeCandidate({
  String candidateId = 'cand-1',
  String sourceId = 'src',
  String patchTitle = '官方补丁',
  String variant = 'base',
  String formatObserved = 'zip',
  List<int>? requiresDlc,
  List<int>? excludesDlc,
}) => {
  'candidate_id': candidateId, 'source_id': sourceId, 'patch_title': patchTitle,
  'source_page': 'https://example.com/game', 'variant': variant, 'languages': const ['zh-CN'],
  'format_observed': formatObserved, 'format_reported': 'zip',
  'match_basis': 'appid', 'version_evidence': const ['v1.0'], 'warnings': const <String>[],
  'requires_dlc': ?requiresDlc, 'excludes_dlc': ?excludesDlc,
};

Map<String, dynamic> makeRow({
  String id = 'inst-1',
  int appid = 42,
  String name = 'Test Game',
  String? localizedName = '测试游戏',
  String libraryPath = r'F:\SteamLibrary',
  String? installPath,
  String availability = 'installed',
  bool patchInstalled = false,
  List<Map<String, dynamic>> patches = const [],
  Map<String, dynamic>? discovery,
  List<Map<String, dynamic>>? sources,
  List<Map<String, dynamic>>? relatedDlc,
}) => {
  'game': {
    'instance_id': id, 'appid': appid, 'name': name, 'localized_name': localizedName,
    'buildid': '100', 'library_path': libraryPath,
    'install_path': installPath ?? '$libraryPath\\steamapps\\common\\$name',
    'availability': availability, 'kind': 'game',
    'related_dlc': ?relatedDlc,
  },
  'patch_installed': patchInstalled, 'patches': patches, 'diagnostics': <dynamic>[],
  'discovery': ?discovery, 'sources': ?sources,
};

Map<String, dynamic> makeScan({
  List<Map<String, dynamic>> rows = const [],
  int settingsRevision = 1,
  List<String> pending = const [],
}) => {
  'settings_revision': settingsRevision, 'diagnostics': <dynamic>[],
  'pending_match_instances': pending, 'installs': rows,
};

Map<String, dynamic> makeProjection(List<Map<String, dynamic>> rows, {int revision = 1}) =>
    {'settings_revision': revision, 'instances': rows};

Map<String, dynamic> makeTx({
  String id = 'tx-1',
  String instanceId = 'inst-1',
  String releaseId = 'rel-1',
  String? selectionId = 'sel-1',
  String state = 'committed',
  bool canFinalize = false,
  String? error,
}) => {
  'transaction_id': id, 'instance_id': instanceId, 'release_id': releaseId,
  'selection_id': selectionId, 'plan_id': 'plan-1', 'state': state, 'direct': true,
  'can_finalize_interrupted_direct': canFinalize, 'error': error,
  'created_at': 1700000000, 'updated_at': 1700000100,
};

Future<void> pumpApp(
  WidgetTester tester,
  Widget home, {
  Size size = const Size(1180, 760),
  double textScale = 1.0,
  bool settle = true,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  Widget child = PatchHubApp(home: home);
  if (textScale != 1.0) {
    child = MediaQuery(
      data: MediaQueryData(size: size, textScaler: TextScaler.linear(textScale)),
      child: child,
    );
  }
  await tester.pumpWidget(child);
  await (settle ? tester.pumpAndSettle() : tester.pump());
}

extension WidgetTesterActions on WidgetTester {
  Future<void> tapAndSettle(Finder finder) async {
    await tap(finder);
    await pumpAndSettle();
  }
}

Widget visualApp(GlobalKey key, Widget child, double textScale) => RepaintBoundary(
  key: key,
  child: PatchHubApp(
    home: Builder(builder: (context) => MediaQuery(
      data: MediaQuery.of(context).copyWith(textScaler: TextScaler.linear(textScale)),
      child: child,
    )),
  ),
);

Future<void> capturePng(GlobalKey key, File file, {double pixelRatio = 1}) async {
  final boundary = key.currentContext!.findRenderObject() as RenderRepaintBoundary;
  final image = await boundary.toImage(pixelRatio: pixelRatio);
  try {
    final bytes = (await image.toByteData(format: ui.ImageByteFormat.png))!;
    await file.writeAsBytes(bytes.buffer.asUint8List());
  } finally {
    image.dispose();
  }
}

Future<void> pumpPatch(
  WidgetTester tester,
  AppModel model, {
  DesktopServices desktop = const DesktopServices(),
  ValueChanged<String>? onMirror,
}) {
  final row = model.snapshot!.rows.single;
  final entries = displayEntries(row);
  final entry = entries.single;
  return pumpApp(tester, Scaffold(body: PatchManagementPage(
    model: model,
    desktop: desktop,
    row: row,
    entry: entry,
    entries: entries,
    patch: entry.patch,
    onEntry: (_) {},
    onMirror: onMirror ?? (_) {},
    onRecords: () {},
  )));
}

Directory tempTestDir([String prefix = 'patchhub-test-']) {
  final dir = Directory.systemTemp.createTempSync(prefix);
  addTearDown(() {
    if (dir.existsSync()) dir.deleteSync(recursive: true);
  });
  return dir;
}

class StaticAppModel extends AppModel {
  StaticAppModel({
    List<Map<String, dynamic>> rows = const [],
    List<Map<String, dynamic>> sources = const [],
    List<Map<String, dynamic>> transactions = const [],
    StubCoreClient? client,
  }) : super(client ?? StubCoreClient()) {
    snapshot = ScanSnapshot(makeScan(rows: rows));
    this.sources = List.of(sources);
    this.transactions = List.of(transactions);
  }
  @override
  Future<void> initialize() async {}
}
