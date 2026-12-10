import 'package:flutter/material.dart';
import 'package:window_manager/window_manager.dart';

import 'source_tasks.dart';

class AppLifecycle extends ChangeNotifier with WindowListener {
  AppLifecycle({this.tasks, this.onReturnToApp, this.beforeClose, this.afterTasksClosed});
  final AppTasks? tasks;
  final VoidCallback? onReturnToApp;
  final Future<void> Function()? beforeClose, afterTasksClosed;
  bool closing = false, readyToExit = false;
  Object? error;

  Future<void> initialize() async {
    windowManager.addListener(this);
    await windowManager.setPreventClose(true);
  }

  @override
  void onWindowClose() async {
    if (closing || readyToExit) return;
    closing = true;
    error = null;
    notifyListeners();
    try {
      final notices = await shutdown();
      readyToExit = true;
      if (notices.isNotEmpty) {
        error = notices.join('\n');
        closing = false;
        notifyListeners();
        return;
      }
      await finishExit();
    } catch (f) {
      error = f;
      closing = false;
      notifyListeners();
    }
  }

  Future<List<String>> shutdown() async {
    await beforeClose?.call();
    final notices = await tasks?.shutdown() ?? <String>[];
    await afterTasksClosed?.call();
    return notices;
  }

  Future<void> finishExit() async {
    try {
      await windowManager.setPreventClose(false);
      await windowManager.hide();
      await windowManager.close();
    } catch (f) {
      error = f;
      closing = false;
      notifyListeners();
      await windowManager.show();
    }
  }

  void returnToApp() {
    tasks?.resume();
    closing = readyToExit = false;
    error = null;
    notifyListeners();
    onReturnToApp?.call();
  }

  @override
  void dispose() {
    windowManager.removeListener(this);
    super.dispose();
  }
}
