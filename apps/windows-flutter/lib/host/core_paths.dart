import 'dart:io';

import '../i18n/app_i18n.dart';

class CorePaths {
  CorePaths({required this.binary, required this.stateDirectory});

  final String binary;
  final String stateDirectory;

  static CorePaths resolve() {
    const root = String.fromEnvironment('PATCHHUB_ROOT');
    final executableDirectory = File(Platform.resolvedExecutable).parent.path;
    final binary = root.isEmpty
        ? '$executableDirectory/patchhub-core.exe'
        : '$root/target/debug/patchhub-core.exe';
    if (!File(binary).existsSync()) {
      throw FileSystemException(tr('windows.corePaths.binaryMissing'), binary);
    }
    const override = String.fromEnvironment('PATCHHUB_STATE_DIR');
    final appData = Platform.environment['APPDATA'];
    if (override.isEmpty && appData == null) {
      throw StateError(tr('windows.corePaths.appDataMissing'));
    }
    return CorePaths(
      binary: binary,
      stateDirectory: override.isNotEmpty ? override : '$appData/PatchHub',
    );
  }

  Map<String, Object?> get host => {
    'roots': <String>[],
    'platform': 'windows',
    'state_dir': stateDirectory,
  };
}
