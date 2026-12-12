import 'package:flutter_test/flutter_test.dart';
import 'package:patchhub_windows/models/library.dart';
import 'package:patchhub_windows/presentation/library_presentation.dart';

import 'support/test_harness.dart';

void main() {
  test('selection identity distinguishes sources and retains legacy releases', () {
    final row = GameRow(makeRow(
      patches: [
        makePatch(releaseId: 'r1', selectionId: 's1', sourceId: 'src_a', candidateId: 'c1'),
        makePatch(releaseId: 'r2', selectionId: 's2', sourceId: 'src_b', candidateId: 'c1'),
        makePatch(releaseId: 'legacy', selectionId: null, sourceId: 'src_a', candidateId: null),
      ],
      discovery: {
        'status': 'publisher_match',
        'candidates': [makeCandidate(candidateId: 'c1', sourceId: 'src_a', patchTitle: '源 A 补丁')],
      },
    ));
    final entries = displayEntries(row);
    expect(entries.map((e) => e.selectionKey), containsAll(['candidate:src_a:c1', 'candidate:src_b:c1', 'legacy']));
  });

  test('candidate transitions retain selectionKey from discovery to installable', () {
    final discRow = GameRow(makeRow(
      discovery: {
        'status': 'fallback_match',
        'candidates': [makeCandidate(candidateId: 'c1', sourceId: 'src_a', patchTitle: '补丁')],
      },
    ));
    final instRow = GameRow(makeRow(
      patches: [makePatch(sourceId: 'src_a', candidateId: 'c1')],
      discovery: {
        'status': 'publisher_match',
        'candidates': [makeCandidate(candidateId: 'c1', sourceId: 'src_a', patchTitle: '补丁')],
      },
    ));
    expect(displayEntries(discRow).single.selectionKey, displayEntries(instRow).single.selectionKey);
  });
}
