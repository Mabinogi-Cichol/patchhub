import 'dart:io';

import 'package:url_launcher/url_launcher.dart';

import '../i18n/app_i18n.dart';

class DesktopServices {
  const DesktopServices();
  Future<void> openGameDirectory(String path) async {
    if (!await Directory(path).exists()) {
      throw FileSystemException(tr('windows.desktop.directoryMissing'), path);
    }
    if (!await launchUrl(Uri.directory(path, windows: true))) {
      throw FileSystemException(tr('windows.desktop.directoryOpenFailed'), path);
    }
  }

  Future<void> openSource(Uri uri) async {
    if (uri.scheme != 'https') {
      throw ArgumentError.value(uri, 'uri', tr('windows.desktop.sourceHttpsRequired'));
    }
    if (!await launchUrl(uri, mode: LaunchMode.externalApplication)) {
      throw StateError(tr('windows.desktop.sourceOpenFailed', {'uri': uri}));
    }
  }
}
