import 'dart:io';

import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart';
import 'package:test/test.dart';

import 'src/suite.dart';

void main() {
  test('nativeview_media_fit_dart value sets, placement, scaling, and sampling suite', () {
    final c = MediaFitCheck();
    runMediaFitSuite(c);
    expect(c.failed, 0, reason: c.failures.join('\n'));
    expect(c.passed, greaterThan(25));
  });

  test('placement replays the Rust-blessed framing fixture', () {
    var fixture = File('../tests/golden/framing.txt');
    if (!fixture.existsSync()) {
      final root = Platform.environment['NV_REPO_ROOT'];
      if (root != null && root.isNotEmpty) {
        fixture = File('$root/packages/modules/media-fit/tests/golden/framing.txt');
      }
    }
    final lines = fixture.readAsLinesSync();
    var cases = 0;
    for (final line in lines.where((l) => l.isNotEmpty && !l.startsWith('#'))) {
      final halves = line.split('|');
      final v = halves[0].trim().split(' ').map(double.parse).toList();
      final out = halves[1].trim().split(' ');
      final p = NvImagePlacement.compute(
        NvMediaRect.fromLTWH(v[0], v[1], v[2], v[3]),
        v[4],
        v[5],
        NvFraming(v[6].toInt(), position: NvObjectPosition(v[7], v[8]), viewBox: NvViewBox(v[9], v[10], v[11], v[12])),
      );
      if (out.first == 'none') {
        expect(p, isNull, reason: line);
      } else {
        expect(p, isNotNull, reason: line);
        final got = [p!.srcRect, p.dstRect, p.imageRect].expand((r) => [r.left, r.top, r.width, r.height]).toList();
        for (var i = 0; i < 12; i++) {
          final want = double.parse(out[i]);
          expect(got[i], closeTo(want, 2e-3 * (want.abs() > 1 ? want.abs() : 1)), reason: '[$i] $line');
        }
      }
      cases++;
    }
    expect(cases, greaterThanOrEqualTo(90));
  });
}
