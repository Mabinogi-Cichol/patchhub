import 'dart:convert';

import 'package:flutter/material.dart';

import '../presentation/desktop_select.dart';

import '../host/core_client.dart';
import '../host/desktop_services.dart';
import '../host/steam_artwork.dart';
import '../presentation/game_artwork.dart';
import '../models/app_model.dart';
import '../models/library.dart';
import '../presentation/library_presentation.dart';
import '../presentation/patch_status_tone.dart';
import 'install_dialog.dart';

part 'patch_action_panel.dart';

class GameInformation extends StatelessWidget {
  const GameInformation({
    super.key,
    required this.row,
    this.showIdentifiers = true,
  });

  final GameRow row;
  final bool showIdentifiers;

  @override
  Widget build(BuildContext context) {
    final labelStyle = Theme.of(context).textTheme.labelLarge
        ?.copyWith(fontWeight: FontWeight.w600);
    return ExpansionTile(
      key: PageStorageKey('${row.id}:game-paths'),
      tilePadding: EdgeInsets.zero,
      childrenPadding: const EdgeInsets.only(bottom: 16),
      expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
      title: const Text('更多游戏信息'),
      children: [
        if (showIdentifiers) ...[
          Text('AppID：', style: labelStyle),
          SelectionArea(child: Text('${row.game['appid']}')),
          const SizedBox(height: 16),
          Text('游戏 Build：', style: labelStyle),
          SelectionArea(child: Text('${row.game['buildid'] ?? '未知'}')),
          const SizedBox(height: 16),
        ],
        Text('安装路径：', style: labelStyle),
        const SizedBox(height: 4),
        SelectionArea(
          child: Text(
            displayGamePath(row.game['install_path'] as String),
            key: const ValueKey('game-install-path'),
          ),
        ),
        const SizedBox(height: 16),
        Text('库位置：', style: labelStyle),
        const SizedBox(height: 4),
        SelectionArea(
          child: Text(
            displayGamePath(row.game['library_path'] as String),
            key: const ValueKey('game-library-path'),
          ),
        ),
      ],
    );
  }
}

class _PatchStatusPanel extends StatelessWidget {
  const _PatchStatusPanel({
    required this.row,
    required this.querying,
    required this.description,
  });

  final GameRow row;
  final bool querying;
  final String description;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final status = rowStatus(row, querying: querying);
    final color = status.tone.color(scheme);
    final caption = TextStyle(color: scheme.onSurfaceVariant, fontSize: 12);
    return Container(
      key: const ValueKey('patch-status-panel'),
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: scheme.outlineVariant),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text('补丁状态', style: theme.textTheme.titleMedium),
          const SizedBox(height: 12),
          Container(
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              color: color.withValues(alpha: .08),
              border: Border.all(color: color.withValues(alpha: .35)),
              borderRadius: BorderRadius.circular(10),
            ),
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
                      Text(
                        status.label,
                        style: TextStyle(
                          color: color,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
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

Map<String, Object?> selectionArguments(Map<String, dynamic> patch) => {
  'selection_id': patch['selection_id'],
};

class PatchManagementPage extends StatefulWidget {
  const PatchManagementPage({
    super.key,
    required this.model,
    this.desktop = const DesktopServices(),
    required this.row,
    required this.entry,
    required this.entries,
    required this.patch,
    required this.onEntry,
    required this.onMirror,
    required this.onRecords,
    this.artwork,
    this.contentBuilder,
    this.coverAnchorKey,
    this.hideCover = false,
  });
  final AppModel model;
  final DesktopServices desktop;
  final GameRow row;
  final DisplayEntry entry;
  final List<DisplayEntry> entries;
  final Map<String, dynamic>? patch;
  final ValueChanged<String> onEntry;
  final ValueChanged<String> onMirror;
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
  final manualUrl = TextEditingController();
  Object? error;
  Map<String, dynamic>? preview;
  final installFocus = FocusNode();
  @override
  void dispose() {
    manualUrl.dispose();
    installFocus.dispose();
    super.dispose();
  }

  Future<void> open(String url) async {
    try {
      await widget.desktop.openSource(Uri.parse(url));
    } catch (failure) {
      if (mounted) setState(() => error = failure);
    }
  }

  Future<void> openDirectory() async {
    try {
      await widget.desktop.openGameDirectory(
        widget.row.game['install_path'] as String,
      );
    } catch (failure) {
      if (mounted) {
        ScaffoldMessenger.of(context)
            .showSnackBar(SnackBar(content: Text('打开游戏目录失败：$failure')));
      }
    }
  }

  Future<void> readPreview() async {
    final patch = widget.patch!;
    setState(() {
      reading = true;
      error = null;
    });
    try {
      final value = await widget.model.client.call('preview', {
        'instance_id': widget.row.id,
        ...selectionArguments(patch),
      }) as Map<String, dynamic>;
      if (mounted) setState(() => preview = value);
    } catch (failure) {
      if (mounted) setState(() => error = failure);
    } finally {
      if (mounted) setState(() => reading = false);
    }
  }

  bool available(Map<String, dynamic> patch) =>
      patch['actions']['automatic']['available'] == true;

  bool get manualReady {
    final uri = Uri.tryParse(manualUrl.text.trim());
    return uri != null &&
        ['https', 'http'].contains(uri.scheme) &&
        uri.host.isNotEmpty;
  }

  Future<void> install() async {
    try {
      final row = widget.model.snapshot?.rows
          .where((row) => row.id == widget.row.id)
          .firstOrNull;
      final Map<String, Object?> arguments;
      if (widget.patch == null) {
        if (!manualReady) return;
        final candidate = widget.entry.candidate!;
        arguments = {
          'instance_id': widget.row.id,
          'manual_download': {
            'source_id': candidate['source_id'],
            'candidate_id': candidate['candidate_id'],
            'url': manualUrl.text.trim(),
          },
          'operation': 'overwrite',
          'cleanup_policy': 'after_commit',
        };
      } else {
        final identity =
            widget.patch!['selection_id'] ?? widget.patch!['release_id'];
        final latest = row?.patches
            .where(
              (patch) =>
                  (patch['selection_id'] ?? patch['release_id']) == identity,
            )
            .firstOrNull;
        if (latest == null) {
          throw const CoreError('selection_stale', '补丁选择已变化，请重新选择');
        }
        if (!available(latest)) return;
        arguments = {
          'instance_id': widget.row.id,
          ...selectionArguments(latest),
          'operation': latest['actions']['primary']['operation'],
          'cleanup_policy': 'after_commit',
        };
      }
      final task = widget.model.tasks.startInstall(arguments);
      final action = await showInstallDialog(
        context,
        model: widget.model,
        task: task,
        game: widget.row.name,
        patch: widget.entry.title,
        artwork: widget.artwork,
      );
      if (mounted) {
        if (action == 'records') {
          widget.onRecords();
        } else {
          installFocus.requestFocus();
        }
      }
    } catch (failure) {
      if (mounted) setState(() => error = failure);
    }
  }

  @override
  Widget build(BuildContext context) {
    final patch = widget.patch;
    final candidates = ((widget.row.discovery?['candidates'] as List?) ?? [])
        .cast<Map<String, dynamic>>();
    final candidate =
        widget.entry.candidate ??
        candidates
            .where((c) => c['candidate_id'] == patch?['candidate_id'])
            .firstOrNull;
    final sourceId =
        (patch?['source_id'] ?? candidate?['source_id']) as String?;
    final url = (patch?['source_page'] ?? candidate?['source_page']) as String?;
    final blockers = patch == null
        ? <dynamic>[]
        : patch['actions']['automatic']['blockers'] as List;
    final busy =
        widget.model.tasks.installation?.running == true ||
        widget.model.scanning ||
        widget.model.tasks.closing;
    final querying = widget.model.queryRunning(widget.row);
    final technicalDetails = patch == null
        ? null
        : ExpansionTile(
            key: PageStorageKey(
              '${widget.row.id}:${widget.entry.selectionKey}:technical',
            ),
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
              OutlinedButton(
                onPressed: reading || busy ? null : readPreview,
                child: Text(reading ? '正在读取变更' : '查看文件变更（可选，只读）'),
              ),
              if (preview != null) ...[
                for (final (index, blocker)
                    in (preview!['blockers'] as List).indexed)
                  SelectableText(
                    statusLabel(blocker),
                    key: PageStorageKey('blocker:$index'),
                  ),
                for (final (index, change)
                    in (preview!['changes'] as List).indexed)
                  ListTile(
                    title: SelectableText(
                      change['path'] as String,
                      key: PageStorageKey('change:$index'),
                    ),
                    subtitle: Text('${change['action']}'),
                  ),
                for (final (index, diagnostic)
                    in (preview!['diagnostics'] as List).indexed)
                  SelectableText(
                    '${diagnostic['message']}',
                    key: PageStorageKey('diagnostic:$index'),
                  ),
              ],
            ],
          );
    final fieldTitleStyle = Theme.of(context).textTheme.labelLarge?.copyWith(
      color: Theme.of(context).colorScheme.onSurfaceVariant,
      fontWeight: FontWeight.w600,
    );
    final details = <Widget>[
      if (widget.entries.length > 1) ...[
        Text('补丁选择', style: fieldTitleStyle),
        DesktopSelect(
          label: '补丁选择',
          value: widget.entry.selectionKey,
          options: [
            for (final entry in widget.entries)
              (value: entry.selectionKey, label: entry.title),
          ],
          onSelected: widget.onEntry,
        ),
        const SizedBox(height: 4),
      ],
      if (widget.entries.length <= 1)
        SelectableText(
          widget.entry.title,
          style: Theme.of(context).textTheme.titleLarge
              ?.copyWith(fontWeight: FontWeight.w700),
        ),
      Wrap(
        spacing: 12,
        runSpacing: 4,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          Text(
            '${sourceName(sourceId, widget.model.sources)} · ${languageLabel(candidate?['languages'] as List?)} · ${formatLabel(candidate, patch)}',
          ),
          if (url != null)
            TextButton.icon(
              style: TextButton.styleFrom(visualDensity: VisualDensity.compact),
              onPressed: () => open(url),
              icon: const Icon(Icons.open_in_new, size: 18),
              label: const Text('来源网页'),
            ),
        ],
      ),
      SelectableText(
        '适用条件：${candidateConditions(candidate, game: widget.row.game)}',
      ),
      if (candidate != null)
        for (final warning in candidate['warnings'] as List)
          Text(statusLabel(warning)),
      if (patch != null) ...[
        Text('适用性：${statusLabel(patch['compatibility'])}'),
        if (widget.entry.choices.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Text('下载项 / 镜像', style: fieldTitleStyle),
          ),
        if (widget.entry.choices.length == 1)
          InputDecorator(
            decoration: const InputDecoration(),
            child: SelectableText(
              '${patch['download_label'] ?? '来源下载'} · ${patch['download_url'] != null ? Uri.parse(patch['download_url'] as String).pathSegments.lastOrNull ?? '下载文件' : patch['name']}',
            ),
          ),
        if (widget.entry.choices.length > 1)
          DesktopSelect(
            label: '下载项 / 镜像',
            value: (patch['selection_id'] ?? patch['release_id']) as String,
            options: [
              for (final choice in widget.entry.choices)
                (
                  value:
                      (choice['selection_id'] ?? choice['release_id'])
                          as String,
                  label:
                      '${choice['download_label'] ?? '来源下载'} · ${choice['download_url'] != null ? Uri.parse(choice['download_url'] as String).pathSegments.lastOrNull ?? '下载文件' : choice['name']}',
                ),
            ],
            onSelected: widget.onMirror,
          ),
        for (final blocker in blockers)
          SelectableText(
            '${statusLabel(blocker['code'])}${blocker['detail'] == null ? '' : '\n${blocker['detail']}'}',
          ),
      ] else if (querying) ...[
        const SizedBox(height: 16),
        Container(
          key: const ValueKey('patch-download-querying'),
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(10),
            border: Border.all(
              color: Theme.of(context).colorScheme.outlineVariant,
            ),
          ),
          child: const Row(
            children: [
              SizedBox(
                width: 18,
                height: 18,
                child: CircularProgressIndicator(strokeWidth: 2),
              ),
              SizedBox(width: 12),
              Expanded(child: Text('正在查询可用下载项，请等待订阅源更新与匹配完成…')),
            ],
          ),
        ),
        if (candidate != null)
          ExpansionTile(
            key: PageStorageKey(
              '${widget.row.id}:${widget.entry.selectionKey}:source-details',
            ),
            title: const Text('来源技术详情'),
            children: [
              SelectableText(
                jsonEncode(candidate),
                key: const PageStorageKey('source-json'),
              ),
            ],
          ),
      ] else ...[
        const SizedBox(height: 16),
        const Text('未找到下载链接'),
        const Text('可打开来源网页，复制 ZIP 或 EXE 下载直链后在下方安装。'),
        TextField(
          controller: manualUrl,
          enabled: !busy,
          onChanged: (_) => setState(() => error = null),
          decoration: InputDecoration(
            labelText: '手动输入下载链接',
            hintText: 'ZIP 或 EXE 的 HTTP(S) 下载直链',
            errorText: manualUrl.text.trim().isNotEmpty && !manualReady
                ? '请输入完整的 HTTP(S) 下载链接'
                : null,
          ),
        ),
        if (candidate != null)
          ExpansionTile(
            key: PageStorageKey(
              '${widget.row.id}:${widget.entry.selectionKey}:source-details',
            ),
            title: const Text('来源技术详情'),
            children: [
              SelectableText(
                jsonEncode(candidate),
                key: const PageStorageKey('source-json'),
              ),
            ],
          ),
      ],
      if (error != null) SelectableText('操作失败：$error'),
    ];
    final scheme = Theme.of(context).colorScheme;
    final ready = patch == null ? (!querying && manualReady) : available(patch);
    final overwrite = patch?['actions']['primary']['label'] == 'overwrite';
    final String statusDescription;
    if (busy) {
      statusDescription = '请等待当前任务完成';
    } else if (patch == null) {
      statusDescription = querying
          ? '正在等待订阅源更新与补丁匹配完成'
          : ready
          ? '安装时读取下载文件'
          : '可从来源网页补充下载直链';
    } else if (!ready) {
      statusDescription = '当前没有可用的自动下载项，可查看其他输入方式';
    } else {
      statusDescription = overwrite ? '可按当前安装路线覆盖安装' : '可按当前安装路线安装此补丁';
    }
    final statusPanel = _PatchStatusPanel(
      row: widget.row,
      querying: querying,
      description: statusDescription,
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        final textScale = MediaQuery.textScalerOf(context).scale(14) / 14;
        final showCover = constraints.maxWidth >= 660;
        final inset = constraints.maxWidth < 660 ? 16.0 : 24.0;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: buildContent(
                ListView(
                  key: PageStorageKey(
                    '${widget.row.id}:${widget.entry.selectionKey}:management',
                  ),
                  padding: EdgeInsets.fromLTRB(inset, 12, inset, 0),
                  children: [
                    Card(
                      child: Padding(
                        padding: EdgeInsets.all(inset),
                        child: LayoutBuilder(
                          builder: (context, card) {
                            final summaryWidth = (card.maxWidth * .32).clamp(
                              320.0 * textScale,
                              360.0 * textScale,
                            );
                            final coverSpace =
                                showCover && widget.artwork != null
                                ? 144.0 + 24
                                : 0.0;
                            final wide =
                                card.maxWidth >=
                                coverSpace +
                                    360 * textScale +
                                    24 +
                                    summaryWidth;
                            return Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                Text(
                                  '补丁信息',
                                  style: Theme.of(context).textTheme.titleMedium
                                      ?.copyWith(fontWeight: FontWeight.w600),
                                ),
                                const SizedBox(height: 20),
                                Row(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    if (showCover &&
                                        widget.artwork != null) ...[
                                      ClipRRect(
                                        key: widget.coverAnchorKey,
                                        borderRadius: BorderRadius.circular(12),
                                        child: SizedBox(
                                          width: wide ? 144 : 112,
                                          height: wide ? 216 : 168,
                                          child: Opacity(
                                            opacity: widget.hideCover ? 0 : 1,
                                            child: GameArtwork(
                                              artwork: widget.artwork!,
                                              kind: ArtworkKind.cover,
                                            ),
                                          ),
                                        ),
                                      ),
                                      const SizedBox(width: 24),
                                    ],
                                    Expanded(
                                      child: Column(
                                        crossAxisAlignment:
                                            CrossAxisAlignment.stretch,
                                        children: [
                                          for (final detail in details)
                                            Padding(
                                              padding: const EdgeInsets.only(
                                                bottom: 8,
                                              ),
                                              child: detail,
                                            ),
                                        ],
                                      ),
                                    ),
                                    if (wide) ...[
                                      const SizedBox(width: 24),
                                      SizedBox(
                                        width: summaryWidth,
                                        child: statusPanel,
                                      ),
                                    ],
                                  ],
                                ),
                                if (!wide) ...[
                                  const SizedBox(height: 20),
                                  statusPanel,
                                ],
                                const SizedBox(height: 16),
                                GameInformation(
                                  row: widget.row,
                                  showIdentifiers: false,
                                ),
                                if (technicalDetails != null) ...[
                                  const SizedBox(height: 16),
                                  Material(
                                    color: scheme.surfaceContainer,
                                    clipBehavior: Clip.antiAlias,
                                    shape: RoundedRectangleBorder(
                                      borderRadius: BorderRadius.circular(12),
                                      side: BorderSide(
                                        color: scheme.outlineVariant,
                                      ),
                                    ),
                                    child: technicalDetails,
                                  ),
                                ],
                              ],
                            );
                          },
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            _PatchActionPanel(
              inset: inset,
              installLabel: patch == null
                  ? '下载并安装'
                  : overwrite
                  ? '覆盖安装补丁'
                  : '安装补丁',
              busy: busy,
              ready: ready,
              installFocus: installFocus,
              openDirectory: openDirectory,
              install: install,
            ),
          ],
        );
      },
    );
  }

  Widget buildContent(Widget management) =>
      widget.contentBuilder?.call(management) ?? management;
}
