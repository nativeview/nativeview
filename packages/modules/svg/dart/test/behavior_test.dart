import 'dart:io';

import 'package:test/test.dart';

import 'src/picture_suite.dart';

List<(int, int, int)> _loadRoundingVectors() {
  final file = File('../tests/fixtures/native_paint.expect');
  return file
      .readAsLinesSync()
      .where((l) => l.startsWith('round '))
      .map((l) {
        final f = l.trim().split(' ');
        return (int.parse(f[1]), int.parse(f[2]), int.parse(f[3]));
      })
      .toList();
}

void main() {
  test('SvgTable metadata, NvSvgPicture decoder, and svg helper parity', () {
    final vectors = _loadRoundingVectors();
    expect(vectors.length, greaterThanOrEqualTo(9));
    final c = SvgCheck();
    runSvgPictureSuite(c, roundingVectors: vectors);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(50));
  });
}
