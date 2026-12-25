import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:url_launcher/url_launcher.dart';

import '../host/remote_server.dart';
import '../i18n/app_i18n.dart';
import 'common_ui.dart';

class RemotePage extends StatefulWidget {
  const RemotePage({super.key, required this.server});
  final RemoteServer server;
  @override
  State<RemotePage> createState() => _RemotePageState();
}

class _RemotePageState extends State<RemotePage> {
  List<({String name, String address})>? addresses;
  String? selected;
  Object? addressError;

  @override
  void initState() {
    super.initState();
    loadAddresses();
  }

  Future<void> loadAddresses() async {
    try {
      final result = await RemoteServer.addresses();
      if (!mounted) return;
      setState(() {
        addresses = result;
        final listening = widget.server.url == null ? null : Uri.parse(widget.server.url!).host;
        selected = result.any((a) => a.address == listening) ? listening : result.firstOrNull?.address;
        addressError = null;
      });
    } catch (f) {
      if (mounted) setState(() => addressError = f);
    }
  }

  void _snack(String msg) {
    if (mounted) showSnack(context, msg);
  }

  Future<void> toggle(bool enabled) async {
    try {
      await (enabled ? widget.server.start(selected!) : widget.server.stop());
    } catch (f) {
      _snack(tr('windows.remote.operationFailed', {'error': f}));
    }
  }

  Future<void> openRemote(String url) async {
    try {
      if (!await launchUrl(Uri.parse(url), mode: LaunchMode.externalApplication)) _snack(tr('windows.remote.openFailed'));
    } catch (f) {
      _snack(tr('windows.remote.openFailedDetail', {'error': f}));
    }
  }

  Future<void> copyKey(String key) async {
    try {
      await Clipboard.setData(ClipboardData(text: key));
      _snack(tr('windows.remote.keyCopied'));
    } catch (f) {
      _snack(tr('windows.remote.copyFailed', {'error': f}));
    }
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.server,
    builder: (ctx, _) {
      Localizations.localeOf(ctx);
      final server = widget.server, theme = Theme.of(ctx);
      return settingsList(ctx, 'remote', 'Remote', tr('windows.remote.description'), [
        const SizedBox(height: 24),
        if (addresses != null && addresses!.isNotEmpty)
          DropdownButtonFormField<String>(
            initialValue: selected,
            isExpanded: true,
            decoration: InputDecoration(labelText: tr('windows.remote.address')),
            items: [for (final a in addresses!) DropdownMenuItem(value: a.address, child: Text('${a.address} · ${a.name}', overflow: TextOverflow.ellipsis))],
            onChanged: server.enabled || server.changing ? null : (v) => setState(() => selected = v),
          ),
        if (addresses?.isEmpty == true) Text(tr('windows.remote.noAddresses')),
        if (addressError != null) SelectableText(tr('windows.remote.addressError', {'error': addressError})),
        if (!server.enabled)
          leftAligned(TextButton.icon(onPressed: server.changing ? null : loadAddresses, icon: const Icon(Icons.refresh), label: Text(tr('windows.remote.refreshAddresses')))),
        SwitchListTile(
          contentPadding: EdgeInsets.zero,
          title: Text(tr('windows.remote.enable')),
          subtitle: Text(server.changing ? tr('windows.remote.starting') : server.enabled ? tr('windows.remote.listening') : tr('windows.remote.off')),
          value: server.enabled,
          onChanged: server.changing || (!server.enabled && selected == null) ? null : toggle,
        ),
        if (server.error != null) SelectableText(tr('windows.remote.startFailed', {'error': server.error})),
        if (server.enabled) ...[
          const SizedBox(height: 12),
          paddedCard(
            margin: EdgeInsets.zero,
            color: theme.colorScheme.surfaceContainerHigh,
            padding: const EdgeInsets.all(20),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(tr('windows.remote.accessAddress'), style: theme.textTheme.labelLarge),
                const SizedBox(height: 4),
                SelectableText(server.url!, style: theme.textTheme.titleMedium),
                const SizedBox(height: 16),
                Text(tr('windows.remote.accessKey'), style: theme.textTheme.labelLarge),
                SelectableText(
                  server.accessKey!,
                  style: theme.textTheme.headlineMedium?.copyWith(
                    fontWeight: FontWeight.w700, letterSpacing: 4,
                    fontFeatures: const [FontFeature.tabularFigures()], color: theme.colorScheme.primary,
                  ),
                ),
                const SizedBox(height: 16),
                Row(children: [
                  Expanded(child: FilledButton.icon(onPressed: () => openRemote(server.url!), icon: const Icon(Icons.open_in_new), label: Text(tr('windows.remote.openPage')))),
                  const SizedBox(width: 12),
                  Expanded(child: FilledButton.tonalIcon(onPressed: () => copyKey(server.accessKey!), icon: const Icon(Icons.copy_outlined), label: Text(tr('windows.remote.copyKey')))),
                ]),
              ],
            ),
          ),
          const SizedBox(height: 16),
          Text(tr('windows.remote.accessHelp')),
        ],
        const SizedBox(height: 20),
        Text(tr('windows.remote.networkWarning')),
      ]);
    },
  );
}
