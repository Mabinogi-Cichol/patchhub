import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/host/download_rate.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';
import 'package:patchhub_windows/presentation/patch_status_tone.dart';

import 'support/test_harness.dart';

void main() {
  useChineseStrings();
  final cases = jsonDecode(
    File('test/fixtures/presentation.json').readAsStringSync(),
  ) as List;
  for (final item in cases) {
    test('TypeScript parity: ${item['name']}', () {
      final row = GameRow(item['row'] as Map<String, dynamic>);
      final entries = displayEntries(row);
      expect([
        for (final entry in entries)
          {
            'kind': entry.installable ? 'installable' : 'discovery',
            'key': entry.key,
            'title': entry.title,
            'choices': entry.choices
                .map((patch) => patch['selection_id'] ?? patch['release_id'])
                .toList(),
          },
      ], item['entries']);
      expect(row.matched, item['matched']);
      expect(needsAttention(row), item['attention']);
      expect(rowStatus(row).label, item['summary']);
      for (final filter in GameFilter.values) {
        expect(
          filterGames([row], filter, '').map((row) => row.id).toList(),
          item['filters'][filter.name],
        );
      }
      expect(
        filterGames([row], GameFilter.all, '${row.game['appid']}'),
        hasLength(1),
      );
      expect(filterGames([row], GameFilter.all, 'not-in-library'), isEmpty);
    });
  }

  test(
    'candidateConditions formats related DLC names and local install status',
    () {
      final dlcCandidate = {
        'variant': 'dlc',
        'requires_dlc': [1390150],
      };
      expect(
        candidateConditions(
          dlcCandidate,
          game: {
            'related_dlc': [
              {'appid': 1390150, 'name': '夏日狂想曲+'},
            ],
            'installed_dlc': [1390150],
          },
        ),
        '扩展 / DLC · 需要 DLC 夏日狂想曲+ (1390150)（已安装）',
      );
      expect(
        candidateConditions(
          dlcCandidate,
          game: {
            'related_dlc': [
              {'appid': 1390150, 'name': '夏日狂想曲+'},
            ],
            'installed_dlc': <int>[],
          },
        ),
        '扩展 / DLC · 需要 DLC 夏日狂想曲+ (1390150)（未检测到安装）',
      );
      expect(
        candidateConditions(
          dlcCandidate,
          game: {
            'related_dlc': <Map<String, dynamic>>[],
            'installed_dlc': [1390150],
          },
        ),
        '扩展 / DLC · 需要 DLC 1390150（已安装）',
      );
    },
  );

  final statusCases = jsonDecode(
    File('../../packages/contracts/fixtures/patch-status.json')
        .readAsStringSync(),
  ) as List;
  for (final item in statusCases) {
    test('shared patch status: ${item['name']}', () {
      final row = GameRow(makeRow(
        id: 'one', appid: 1, name: 'Game',
        patchInstalled: item['patch_installed'] as bool,
        patches: item['has_action'] == true ? [makePatch()] : [],
        discovery: {'candidates': item['has_source'] == true ? [{'match_basis': 'appid'}] : []},
      ));
      expect(rowStatus(row).label, item['status']);
      expect(
        filterGames([row], GameFilter.installed, '').length,
        item['installed_count'],
      );
    });
  }

  test('rowStatus reports querying when game has no installed patch', () {
    final row = GameRow({
      'game': {
        'instance_id': '1227890|root|dir',
        'appid': 1227890,
        'name': 'Summer Memories',
        'availability': 'installed',
        'install_path': r'C:\Games\Summer',
        'library_path': r'C:\Games',
      },
      'patch_installed': false,
      'patches': <Map<String, dynamic>>[],
      'discovery': {
        'status': 'pending',
        'candidates': <Map<String, dynamic>>[],
      },
    });
    expect(rowStatus(row), (label: '暂无补丁结果', tone: PatchStatusTone.neutral));
    expect(rowStatus(row, querying: true), (
      label: '正在查询',
      tone: PatchStatusTone.querying,
    ));
  });

  test('displayEntries sorts base before dlc, groups mirrors, and keeps discovery candidates', () {
    final row = GameRow(makeRow(
      patches: [
        makePatch(releaseId: 'r-dlc', selectionId: 's-dlc', candidateId: 'c-dlc', name: 'DLC 补丁'),
        makePatch(releaseId: 'r-base-1', selectionId: 's-base-1', candidateId: 'c-base', name: '本体补丁 1', downloadUrl: 'https://a/1.zip'),
        makePatch(releaseId: 'r-base-2', selectionId: 's-base-2', candidateId: 'c-base', name: '本体补丁 2', downloadUrl: 'https://a/2.zip'),
      ],
      discovery: {
        'status': 'publisher_match',
        'candidates': [
          makeCandidate(candidateId: 'c-dlc', variant: 'dlc', patchTitle: 'DLC 标题'),
          makeCandidate(candidateId: 'c-base', variant: 'base', patchTitle: '本体标题'),
          makeCandidate(candidateId: 'c-disc', variant: 'unknown', patchTitle: '仅发现'),
        ],
      },
    ));
    final entries = displayEntries(row);
    expect(entries.map((e) => e.title).toList(), ['本体标题', 'DLC 标题', '仅发现']);
    expect(entries.first.choices.length, 2);
    expect(entries.last.installable, isFalse);
  });

  test('rowStatus, candidateConditions, languageLabel, formatLabel, displayGamePath, DownloadRate', () {
    expect(rowStatus(GameRow(makeRow(patchInstalled: true))).tone, PatchStatusTone.success);
    expect(rowStatus(GameRow(makeRow()), querying: true).tone, PatchStatusTone.querying);
    expect(rowStatus(GameRow(makeRow(patches: [makePatch()]))).label, '有可用补丁');
    expect(rowStatus(GameRow(makeRow())).label, '暂无补丁结果');

    final cond = candidateConditions(
      makeCandidate(variant: 'dlc', requiresDlc: [10, 20], excludesDlc: [30]),
      game: {'related_dlc': [{'appid': 10, 'name': '资料片'}], 'installed_dlc': [10]},
    );
    expect(cond, stringContainsInOrder(['扩展 / DLC', '资料片 (10)（已安装）', '20（未检测到安装）', '仅适用于未使用 DLC 30']));
    expect(languageLabel(['zh-CN', 'ja']), '简体中文、日文');
    expect(languageLabel(null), '语言待确认');
    expect(formatLabel(makeCandidate(formatObserved: 'exe'), null), 'EXE');
    expect(formatLabel(null, makePatch(supportLevel: 'publisher_zip')), 'ZIP');
    expect(formatLabel(null, makePatch(supportLevel: 'publisher_7z')), '7Z');
    expect(statusLabel('committed'), '安装完成');

    expect(displayGamePath(r'\\?\C:\Games\A'), r'C:\Games\A');
    expect(displayGamePath(r'\\?\UNC\server\share\A'), r'\\server\share\A');
    expect(displayGamePath('/mnt/games/A'), '/mnt/games/A');

    final rate = DownloadRate();
    rate.update('downloading', 1000, const Duration(seconds: 1));
    expect(rate.bytesPerSecond, isNull);
    rate.update('downloading', 3000, const Duration(seconds: 3));
    expect(rate.bytesPerSecond, closeTo(1000, 1));
    rate.update('extracting', 0, const Duration(seconds: 4));
    expect(rate.bytesPerSecond, isNull);
  });
}
