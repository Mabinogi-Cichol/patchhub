import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';

import '../app.dart';
import '../i18n/app_i18n.dart';
import '../models/app_model.dart';
import '../presentation/desktop_select.dart';
import 'app_update_panel.dart';
import 'cache_page.dart';
import 'common_ui.dart';
import 'remote_page.dart';
import 'source_pages.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({super.key, required this.model});
  final AppModel model;
  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  int selected = 0;
  bool cacheVisited = false, remoteVisited = false;

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final scheme = Theme.of(context).colorScheme;
    return Row(children: [
      SizedBox(
        width: 232,
        child: Material(
          color: scheme.surface,
          child: ListView(
            padding: const EdgeInsets.all(12),
            children: [
              Padding(padding: const EdgeInsets.fromLTRB(12, 16, 12, 24), child: Text(tr('windows.settings.title'), style: Theme.of(context).textTheme.titleLarge)),
              for (final (i, label, icon) in [
                (0, tr('windows.settings.sources'), Icons.folder_open_outlined),
                (1, tr('windows.settings.cache'), Icons.storage_outlined),
                (2, 'Remote', Icons.wifi_outlined),
                (3, tr('windows.settings.about'), Icons.info_outline),
              ])
                Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: ListTile(
                    selected: selected == i,
                    selectedTileColor: scheme.secondary.withValues(alpha: 0.16),
                    selectedColor: scheme.secondary,
                    shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
                    leading: Icon(icon, size: 20),
                    title: Text(label),
                    onTap: () => setState(() {
                      selected = i;
                      if (i == 1) cacheVisited = true;
                      if (i == 2) remoteVisited = true;
                    }),
                  ),
                ),
            ],
          ),
        ),
      ),
      const VerticalDivider(width: 1),
      Expanded(
        child: IndexedStack(
          index: selected,
          children: [
            GlobalSourcesPage(model: widget.model),
            cacheVisited
                ? ListenableBuilder(
                    listenable: widget.model,
                    builder: (_, _) => CachePage(model: widget.model.cache, sourceTaskRunning: widget.model.sourceTaskRunning),
                  )
                : const SizedBox.shrink(),
            remoteVisited ? RemotePage(server: widget.model.remote) : const SizedBox.shrink(),
            const AboutPage(),
          ],
        ),
      ),
    ]);
  }
}

class AboutPage extends StatelessWidget {
  const AboutPage({super.key});

  @override
  Widget build(BuildContext context) {
    Localizations.localeOf(context);
    final theme = Theme.of(context).textTheme;
    final language = tr('windows.settings.language');
    final scope = AppUpdateScope.maybeOf(context);
    return settingsList(context, 'about', tr('windows.settings.about'), tr('windows.settings.aboutDescription'), [
      const SizedBox(height: 32),
      Text('PatchHub', style: theme.headlineMedium),
      const SizedBox(height: 8),
      Text(tr('windows.settings.appDescription')),
      const SizedBox(height: 24),
      paddedCard(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(language, style: theme.titleMedium),
            const SizedBox(height: 8),
            SizedBox(
              width: 280,
              child: DesktopSelect(
                label: language,
                value: PatchHubApp.localePreferenceOf(context),
                options: [
                  (value: 'auto', label: tr('windows.settings.systemLanguage')),
                  (value: 'zh-CN', label: tr('windows.settings.simplifiedChinese')),
                  (value: 'zh-TW', label: tr('windows.settings.traditionalChinese')),
                  (value: 'en', label: 'English'),
                  (value: 'ja', label: tr('windows.settings.japanese')),
                ],
                onSelected: (preference) {
                  try {
                    PatchHubApp.setLocalePreference(context, preference);
                  } on FileSystemException catch (error) {
                    showSnack(context, tr('windows.settings.languageSaveFailed', {'error': error}));
                  }
                },
              ),
            ),
          ],
        ),
      ),
      if (scope == null)
        Text(tr('windows.settings.updateUnavailable'))
      else
        _updateCard(scope),
    ]);
  }

  Widget _updateCard(AppUpdateScope scope) {
    final u = scope.update;
    return ListenableBuilder(
      listenable: u,
      builder: (ctx, _) {
        final state = u.result['state'], theme = Theme.of(ctx).textTheme;
        final tag = {'tag': u.result['tag']};
        final status = switch (state) {
          'checking' => tr('windows.settings.checkingForUpdates'),
          'up_to_date' => tr('windows.settings.upToDate'),
          'available' => tr(u.skipped ? 'windows.settings.updateSkipped' : 'windows.settings.updateAvailable', tag),
          'downloading' => u.downloadLabel,
          'ready' => tr('windows.settings.updateReady', tag),
          'failed' || 'unavailable' => tr('windows.settings.updateFailed', {'error': u.result['error']}),
          _ => tr('windows.settings.updateNotChecked'),
        };
        return paddedCard(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(spacing: 24, runSpacing: 16, crossAxisAlignment: WrapCrossAlignment.center, children: [
                Text(tr('windows.settings.currentVersion', {'version': u.current}), style: theme.titleLarge),
                refreshActionButton(
                  onPressed: u.busy || state == 'ready' ? null : () => unawaited(u.check(manual: true)),
                  label: tr(state == 'checking' ? 'windows.settings.checking' : 'windows.settings.checkForUpdates'),
                ),
              ]),
              const Divider(height: 32),
              Semantics(liveRegion: true, child: SelectableText(status)),
              const SizedBox(height: 8),
              Text(tr('windows.settings.lastSuccessfulCheck', {'time': sourceTime(u.data['last_success_at'])})),
              if (u.hasUpdate || u.outcome != null) TextButton(onPressed: scope.showDetails, child: Text(tr('windows.settings.viewUpdate'))),
            ],
          ),
        );
      },
    );
  }
}
