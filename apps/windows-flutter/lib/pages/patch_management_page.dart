import 'dart:convert';

import 'package:flutter/material.dart';

import '../host/core_client.dart';
import '../host/desktop_services.dart';
import '../host/steam_artwork.dart';
import '../models/app_model.dart';
import '../models/library.dart';
import '../presentation/desktop_select.dart';
import '../presentation/game_artwork.dart';
import '../presentation/library_presentation.dart';
import '../presentation/patch_status_tone.dart';
import 'common_ui.dart';
import 'install_dialog.dart';

part 'patch_action_panel.dart';

class GameInformation extends StatelessWidget {
  const GameInformation({super.key, required this.row, this.showIdentifiers = true});
  final GameRow row;
  final bool showIdentifiers;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.labelLarge?.copyWith(fontWeight: FontWeight.w600);
    return ExpansionTile(
      key: PageStorageKey('${row.id}:game-paths'),
      tilePadding: EdgeInsets.zero,
      childrenPadding: const EdgeInsets.only(bottom: 16),
      expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
      title: const Text('更多游戏信息'),
      children: [
        if (showIdentifiers) ...[
          Text('AppID：', style: style),
          SelectionArea(child: Text('${row.game['appid']}')),
          const SizedBox(height: 16),
          Text('游戏 Build：', style: style),
          SelectionArea(child: Text('${row.game['buildid'] ?? '未知'}')),
          const SizedBox(height: 16),
        ],
        Text('安装路径：', style: style),
        const SizedBox(height: 4),
        SelectionArea(child: Text(displayGamePath(row.game['install_path'] as String), key: const ValueKey('game-install-path'))),
        const SizedBox(height: 16),
        Text('库位置：', style: style),
        const SizedBox(height: 4),
        SelectionArea(child: Text(displayGamePath(row.game['library_path'] as String), key: const ValueKey('game-library-path'))),
      ],
    );
  }
}

class _PatchStatusPanel extends StatelessWidget {
  const _PatchStatusPanel({required this.row, required this.querying, required this.description});
  final GameRow row;
  final bool querying;
  final String description;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context), scheme = theme.colorScheme;
    final status = rowStatus(row, querying: querying), color = status.tone.color(scheme);
    final caption = TextStyle(color: scheme.onSurfaceVariant, fontSize: 12);
    return borderedBox(
      context,
      key: const ValueKey('patch-status-panel'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('补丁状态', style: theme.textTheme.titleMedium),
          const SizedBox(height: 12),
          borderedBox(
            context,
            radius: 10,
            color: color.withValues(alpha: .08),
            borderColor: color.withValues(alpha: .35),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(
                  switch (status.tone) {
                    PatchStatusTone.success => Icons.check_circle_outline,
                    PatchStatusTone.querying => Icons.hourglass_top,
                    _ => Icons.download_outlined,
                  },
                  color: color,
                  size: 26,
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(status.label, style: TextStyle(color: color, fontWeight: FontWeight.w600)),
                      const SizedBox(height: 4),
                      Text(description, style: caption),
                    ],
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(height: 24),
          Text('游戏信息', style: theme.textTheme.titleMedium),
          const SizedBox(height: 12),
          Text('AppID', style: caption),
          SelectableText('${row.game['appid']}'),
          const Divider(height: 24),
          Text('游戏 Build', style: caption),
          SelectableText('${row.game['buildid'] ?? '未知'}'),
        ],
      ),
    );
  }
}

Map<String, Object?> selectionArguments(Map<String, dynamic> patch) => {'selection_id': patch['selection_id']};

String _choiceLabel(Map<String, dynamic> c) {
  final url = c['download_url'] as String?;
  return '${c['download_label'] ?? '来源下载'} · ${url != null ? Uri.parse(url).pathSegments.lastOrNull ?? '下载文件' : c['name']}';
}

class PatchManagementPage extends StatefulWidget {
  const PatchManagementPage({
    super.key, required this.model, this.desktop = const DesktopServices(),
    required this.row, required this.entry, required this.entries, required this.patch,
    required this.onEntry, required this.onMirror, required this.onRecords,
    this.artwork, this.contentBuilder, this.coverAnchorKey, this.hideCover = false,
  });
  final AppModel model;
  final DesktopServices desktop;
  final GameRow row;
  final DisplayEntry entry;
  final List<DisplayEntry> entries;
  final Map<String, dynamic>? patch;
  final ValueChanged<String> onEntry, onMirror;
  final VoidCallback onRecords;
  final Future<SteamArtwork>? artwork;
  final Widget Function(Widget management)? contentBuilder;
  final GlobalKey? coverAnchorKey;
  final bool hideCover;
  @override
  State<PatchManagementPage> createState() => _PatchManagementPageState();
}

class _PatchManagementPageState extends State<PatchManagementPage> {
  bool reading = false;
  final manualUrl = TextEditingController(), installFocus = FocusNode();
  Object? error;
  Map<String, dynamic>? preview;

  @override
  void dispose() {
    manualUrl.dispose();
    installFocus.dispose();
    super.dispose();
  }

  Future<void> open(String url) async {
    try {
      await widget.desktop.openSource(Uri.parse(url));
    } catch (f) {
      if (mounted) setState(() => error = f);
    }
  }

  Future<void> openDirectory() async {
    try {
      await widget.desktop.openGameDirectory(widget.row.game['install_path'] as String);
    } catch (f) {
      if (mounted) showSnack(context, '打开游戏目录失败：$f');
    }
  }

  Future<void> readPreview() async {
    setState(() {
      reading = true;
      error = null;
    });
    try {
      final value = await widget.model.client.call('preview', {
        'instance_id': widget.row.id,
        ...selectionArguments(widget.patch!),
      }) as Map<String, dynamic>;
      if (mounted) setState(() => preview = value);
    } catch (f) {
      if (mounted) setState(() => error = f);
    } finally {
      if (mounted) setState(() => reading = false);
    }
  }

  bool available(Map<String, dynamic> patch) => patch['actions']['automatic']['available'] == true;
  bool get manualReady {
    final uri = Uri.tryParse(manualUrl.text.trim());
    return uri != null && const {'https', 'http'}.contains(uri.scheme) && uri.host.isNotEmpty;
  }

  Future<void> install() async {
    try {
      final row = widget.model.snapshot?.rows.where((r) => r.id == widget.row.id).firstOrNull;
      final arguments = <String, Object?>{'instance_id': widget.row.id, 'cleanup_policy': 'after_commit'};
      if (widget.patch == null) {
        if (!manualReady) return;
        final c = widget.entry.candidate!;
        arguments.addAll({
          'manual_download': {'source_id': c['source_id'], 'candidate_id': c['candidate_id'], 'url': manualUrl.text.trim()},
          'operation': 'overwrite',
        });
      } else {
        final id = patchKey(widget.patch);
        final latest = row?.patches.where((p) => patchKey(p) == id).firstOrNull;
        if (latest == null) throw const CoreError('selection_stale', '补丁选择已变化，请重新选择');
        if (!available(latest)) return;
        arguments.addAll({
          ...selectionArguments(latest),
          'operation': latest['actions']['primary']['operation'],
        });
      }
      final action = await showInstallDialog(
        context,
        model: widget.model,
        task: widget.model.tasks.startInstall(arguments),
        game: widget.row.name,
        patch: widget.entry.title,
        artwork: widget.artwork,
      );
      if (mounted) action == 'records' ? widget.onRecords() : installFocus.requestFocus();
    } catch (f) {
      if (mounted) setState(() => error = f);
    }
  }

  @override
  Widget build(BuildContext context) {
    final patch = widget.patch;
    final candidate = widget.entry.candidateFor(widget.row, patch);
    final sourceId = (patch?['source_id'] ?? candidate?['source_id']) as String?;
    final url = (patch?['source_page'] ?? candidate?['source_page']) as String?;
    final blockers = patch == null ? const [] : patch['actions']['automatic']['blockers'] as List;
    final busy = widget.model.tasks.installation?.running == true || widget.model.scanning || widget.model.tasks.closing;
    final querying = widget.model.queryRunning(widget.row);
    final theme = Theme.of(context), scheme = theme.colorScheme;
    final fieldTitleStyle = theme.textTheme.labelLarge?.copyWith(color: scheme.onSurfaceVariant, fontWeight: FontWeight.w600);

    final technicalDetails = patch == null
        ? null
        : ExpansionTile(
            key: PageStorageKey('${widget.row.id}:${widget.entry.selectionKey}:technical'),
            title: const Text('文件与技术详情'),
            expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
            childrenPadding: const EdgeInsets.all(16),
            leading: const Icon(Icons.description_outlined),
            subtitle: const Text('补丁文件、版本依据与变更预览'),
            children: [
              SelectableText(
                '发行标识：${patch['release_id']}\n选择标识：${patch['selection_id'] ?? '无'}\n下载地址：${patch['download_url'] ?? '无'}',
                key: const PageStorageKey('release-details'),
              ),
              if (candidate != null)
                SelectableText(
                  '身份依据：${candidate['match_basis']}\n版本依据：${(candidate['version_evidence'] as List).join('、')}',
                  key: const PageStorageKey('candidate-details'),
                ),
              OutlinedButton(onPressed: reading || busy ? null : readPreview, child: Text(reading ? '正在读取变更' : '查看文件变更（可选，只读）')),
              if (preview != null) ...[
                for (final (i, b) in (preview!['blockers'] as List).indexed) SelectableText(statusLabel(b), key: PageStorageKey('blocker:$i')),
                for (final (i, c) in (preview!['changes'] as List).indexed)
                  ListTile(title: SelectableText(c['path'] as String, key: PageStorageKey('change:$i')), subtitle: Text('${c['action']}')),
                for (final (i, d) in (preview!['diagnostics'] as List).indexed) SelectableText('${d['message']}', key: PageStorageKey('diagnostic:$i')),
              ],
            ],
          );

    final details = <Widget>[
      if (widget.entries.length > 1) ...[
        Text('补丁选择', style: fieldTitleStyle),
        DesktopSelect(
          label: '补丁选择',
          value: widget.entry.selectionKey,
          options: [for (final e in widget.entries) (value: e.selectionKey, label: e.title)],
          onSelected: widget.onEntry,
        ),
        const SizedBox(height: 4),
      ] else
        SelectableText(widget.entry.title, style: theme.textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w700)),
      Wrap(
        spacing: 12,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          Text('${sourceName(sourceId, widget.model.sources)} · ${languageLabel(candidate?['languages'] as List?)} · ${formatLabel(candidate, patch)}'),
          if (url != null)
            TextButton.icon(
              style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
              onPressed: () => open(url),
              icon: const Icon(Icons.open_in_new, size: 18),
              label: const Text('来源网页'),
            ),
        ],
      ),
      SelectableText('适用条件：${candidateConditions(candidate, game: widget.row.game)}'),
      if (candidate != null) for (final w in candidate['warnings'] as List) Text(statusLabel(w)),
      if (patch != null) ...[
        Text('适用性：${statusLabel(patch['compatibility'])}'),
        if (widget.entry.choices.isNotEmpty) Padding(padding: const EdgeInsets.only(top: 8), child: Text('下载项 / 镜像', style: fieldTitleStyle)),
        if (widget.entry.choices.length == 1) InputDecorator(decoration: const InputDecoration(), child: SelectableText(_choiceLabel(patch))),
        if (widget.entry.choices.length > 1)
          DesktopSelect(
            label: '下载项 / 镜像',
            value: patchKey(patch)!,
            options: [for (final c in widget.entry.choices) (value: patchKey(c)!, label: _choiceLabel(c))],
            onSelected: widget.onMirror,
          ),
        for (final b in blockers) SelectableText('${statusLabel(b['code'])}${b['detail'] == null ? '' : '\n${b['detail']}'}'),
      ] else ...[
        const SizedBox(height: 16),
        if (querying)
          borderedBox(
            context,
            key: const ValueKey('patch-download-querying'),
            radius: 10,
            child: const Row(children: [
              SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2)),
              SizedBox(width: 12),
              Expanded(child: Text('正在查询可用下载项，请等待订阅源更新与匹配完成…')),
            ]),
          )
        else ...[
          const Text('未找到下载链接'),
          const Text('可打开来源网页，复制 ZIP、7Z 或 EXE 下载直链后在下方安装。'),
          TextField(
            controller: manualUrl,
            enabled: !busy,
            onChanged: (_) => setState(() => error = null),
            decoration: InputDecoration(
              labelText: '手动输入下载链接',
              hintText: 'ZIP、7Z 或 EXE 的 HTTP(S) 下载直链',
              errorText: manualUrl.text.trim().isNotEmpty && !manualReady ? '请输入完整的 HTTP(S) 下载链接' : null,
            ),
          ),
        ],
        if (candidate != null)
          ExpansionTile(
            key: PageStorageKey('${widget.row.id}:${widget.entry.selectionKey}:source-details'),
            title: const Text('来源技术详情'),
            children: [SelectableText(jsonEncode(candidate), key: const PageStorageKey('source-json'))],
          ),
      ],
      if (error != null) SelectableText('操作失败：$error'),
    ];

    final ready = patch == null ? (!querying && manualReady) : available(patch);
    final overwrite = patch?['actions']['primary']['label'] == 'overwrite';
    final statusPanel = _PatchStatusPanel(
      row: widget.row,
      querying: querying,
      description: busy
          ? '请等待当前任务完成'
          : patch == null
          ? (querying ? '正在等待订阅源更新与补丁匹配完成' : ready ? '安装时读取下载文件' : '可从来源网页补充下载直链')
          : !ready
          ? '当前没有可用的自动下载项，可查看其他输入方式'
          : overwrite ? '可按当前安装路线覆盖安装' : '可按当前安装路线安装此补丁',
    );

    return LayoutBuilder(
      builder: (ctx, c) {
        final textScale = MediaQuery.textScalerOf(ctx).scale(14) / 14;
        final showCover = c.maxWidth >= 660, inset = showCover ? 24.0 : 16.0;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: buildContent(
                ListView(
                  key: PageStorageKey('${widget.row.id}:${widget.entry.selectionKey}:management'),
                  padding: EdgeInsets.fromLTRB(inset, 12, inset, 0),
                  children: [
                    paddedCard(
                      padding: EdgeInsets.all(inset),
                      child: LayoutBuilder(
                        builder: (_, card) {
                          final summaryWidth = (card.maxWidth * .32).clamp(320.0 * textScale, 360.0 * textScale);
                          final wide = card.maxWidth >= (showCover && widget.artwork != null ? 168.0 : 0.0) + 360 * textScale + 24 + summaryWidth;
                          return Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              Text('补丁信息', style: theme.textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600)),
                              const SizedBox(height: 20),
                              Row(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  if (showCover && widget.artwork != null) ...[
                                    ClipRRect(
                                      key: widget.coverAnchorKey,
                                      borderRadius: BorderRadius.circular(12),
                                      child: SizedBox(
                                        width: wide ? 144 : 112,
                                        height: wide ? 216 : 168,
                                        child: Opacity(opacity: widget.hideCover ? 0 : 1, child: GameArtwork(artwork: widget.artwork!, kind: ArtworkKind.cover)),
                                      ),
                                    ),
                                    const SizedBox(width: 24),
                                  ],
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.stretch,
                                      children: [for (final d in details) Padding(padding: const EdgeInsets.only(bottom: 8), child: d)],
                                    ),
                                  ),
                                  if (wide) ...[const SizedBox(width: 24), SizedBox(width: summaryWidth, child: statusPanel)],
                                ],
                              ),
                              if (!wide) ...[const SizedBox(height: 20), statusPanel],
                              const SizedBox(height: 16),
                              GameInformation(row: widget.row, showIdentifiers: false),
                              if (technicalDetails != null) ...[
                                const SizedBox(height: 16),
                                Material(
                                  color: scheme.surfaceContainer,
                                  clipBehavior: Clip.antiAlias,
                                  shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12), side: BorderSide(color: scheme.outlineVariant)),
                                  child: technicalDetails,
                                ),
                              ],
                            ],
                          );
                        },
                      ),
                    ),
                  ],
                ),
              ),
            ),
            _PatchActionPanel(
              inset: inset,
              installLabel: patch == null ? '下载并安装' : overwrite ? '覆盖安装补丁' : '安装补丁',
              busy: busy, ready: ready, installFocus: installFocus, openDirectory: openDirectory, install: install,
            ),
          ],
        );
      },
    );
  }

  Widget buildContent(Widget management) => widget.contentBuilder?.call(management) ?? management;
}
