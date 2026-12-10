import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:patchhub_windows/host/core_client.dart';
import 'package:patchhub_windows/host/core_paths.dart';
import 'package:patchhub_windows/models/library.dart';

ScanSnapshot scanFixture() {
  final corpus = jsonDecode(File('../../packages/contracts/fixtures/v5/cases.json').readAsStringSync());
  final response = (corpus['responses'] as List).firstWhere((test) => test['name'] == 'scan-success');
  return ScanSnapshot(response['response']['result'] as Map<String, dynamic>);
}

String dartExecutable() {
  final config = File('.dart_tool/package_config.json').absolute;
  final packages = jsonDecode(config.readAsStringSync())['packages'] as List;
  final flutter = packages.singleWhere(
    (package) => package['name'] == 'flutter',
  );
  final sdk = Directory.fromUri(
    config.uri.resolve(flutter['rootUri'] as String),
  ).parent.parent;
  return '${sdk.path}/bin/cache/dart-sdk/bin/dart${Platform.isWindows ? '.exe' : ''}';
}

class ProcessFixtureClient extends CoreClient {
  ProcessFixtureClient(this.scenario, {this.gate})
    : super(CorePaths(binary: '', stateDirectory: ''), const WireProtocol());
  final String scenario;
  final Completer<void>? gate;
  @override
  Future<Map<String, dynamic>> capabilities() async {
    await gate?.future;
    return super.capabilities();
  }

  @override
  Future<Process> startProcess(String channel) => Process.start(
    dartExecutable(),
    [File('test/support/fake_core.dart').absolute.path, channel, scenario],
  );
}
