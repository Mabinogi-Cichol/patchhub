import '../i18n/app_i18n.dart';
import 'package:flutter/material.dart';
import 'package:window_manager/window_manager.dart';

import '../app.dart';

class DesktopToolbar extends StatelessWidget {
  const DesktopToolbar({super.key, required this.actions});
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final brightness = Theme.of(context).brightness;
    return Material(
      color: Theme.of(context).colorScheme.surface,
      child: SizedBox(
        height: 52,
        child: Row(
          children: [
            Expanded(
              child: GestureDetector(
                onSecondaryTap: windowManager.popUpWindowMenu,
                child: DragToMoveArea(
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 20),
                    child: Row(
                      children: [
                        Image.asset('assets/branding/logo.png', width: 24, height: 24),
                        const SizedBox(width: 12),
                        const Flexible(
                          child: Text(
                            'PatchHub',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
            ...actions,
            const SizedBox(width: 8),
            Tooltip(message: tr('windows.library.minimize'), child: WindowCaptionButton.minimize(brightness: brightness, onPressed: windowManager.minimize)),
            Tooltip(
              message: tr('windows.library.maximize_restore'),
              child: WindowCaptionButton.maximize(
                brightness: brightness,
                onPressed: () async => await windowManager.isMaximized() ? windowManager.unmaximize() : windowManager.maximize(),
              ),
            ),
            Tooltip(
              message: tr('windows.library.close'),
              child: WindowCaptionButton.close(
                brightness: brightness,
                onPressed: PatchHubApp.closeHandlerOf(context) ?? windowManager.close,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
