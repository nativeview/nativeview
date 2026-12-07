// Non-flaky Flutter paint & scene-sync benchmark harness:
// measures `NvScenePainter.paint` and live `NvCanvasController` (`libnv_runtime`) scene sync
// across 100 and 1,000 nodes (solid fills, outer & inset box shadows, linear & radial gradients,
// rounded overflow clips, 2D transforms, text labels, and incremental dirty/moved frames) with
// structured latency output (mean / p50 / p95 / min / max in microseconds).
//
// Run standalone with higher iteration counts via:
//   NV_BENCH_ITERS=50 flutter test test/paint_sync_bench_test.dart
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

final class _BenchResult {
  const _BenchResult({
    required this.scenario,
    required this.nodes,
    required this.iters,
    required this.meanUs,
    required this.p50Us,
    required this.p95Us,
    required this.minUs,
    required this.maxUs,
  });

  final String scenario;
  final int nodes;
  final int iters;
  final double meanUs;
  final double p50Us;
  final double p95Us;
  final double minUs;
  final double maxUs;

  Map<String, Object> toJson() => <String, Object>{
        'scenario': scenario,
        'nodes': nodes,
        'iters': iters,
        'mean_us': double.parse(meanUs.toStringAsFixed(1)),
        'p50_us': double.parse(p50Us.toStringAsFixed(1)),
        'p95_us': double.parse(p95Us.toStringAsFixed(1)),
        'min_us': double.parse(minUs.toStringAsFixed(1)),
        'max_us': double.parse(maxUs.toStringAsFixed(1)),
      };
}

_BenchResult _measure(String scenario, int nodes, int iters, int warmup, void Function(int iter) body) {
  for (var i = 0; i < warmup; i++) {
    body(-1 - i);
  }
  final samples = List<double>.filled(iters, 0.0);
  final sw = Stopwatch();
  for (var i = 0; i < iters; i++) {
    sw
      ..reset()
      ..start();
    body(i);
    sw.stop();
    samples[i] = sw.elapsedMicroseconds.toDouble();
  }
  samples.sort();
  var sum = 0.0;
  for (final s in samples) {
    sum += s;
  }
  final p50 = samples[(iters * 0.50).floor().clamp(0, iters - 1)];
  final p95 = samples[(iters * 0.95).floor().clamp(0, iters - 1)];
  return _BenchResult(
    scenario: scenario,
    nodes: nodes,
    iters: iters,
    meanUs: sum / iters,
    p50Us: p50,
    p95Us: p95,
    minUs: samples.first,
    maxUs: samples.last,
  );
}

final class _RichSceneFixture {
  _RichSceneFixture(this.tree, this.resources, this.nodeCount);

  final NvSceneTree tree;
  final InMemorySceneResources resources;
  final int nodeCount;
}

/// Builds a deterministic [count]-node scene exercising solid fills, outer/inset box shadows,
/// linear/radial gradients, rounded overflow clips, transforms, and text labels. When [frameTick]
/// advances, [dirtyFraction] of leaf cards move, recolor, and update their text label.
_RichSceneFixture _buildRichScene(int count, {int frameTick = 0, double dirtyFraction = 0.0}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 1280, 720));
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(18, 22, 30))
    ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color, TypographyTable.fontSize])
    ..bits(typographyShape, root, TypographyTable.color, packRgba(235, 240, 248))
    ..f32(typographyShape, root, TypographyTable.fontSize, 12);

  final payloads = <int, (Key64, Uint8List)>{
    1: (
      VisualTable.boxShadowsResourceKind,
      encodeBoxShadows(<NvBoxShadow>[
        NvBoxShadow(offsetX: 0, offsetY: 4, blurRadius: 10, spreadRadius: 0, color: packRgba(0, 0, 0, 96)),
        NvBoxShadow(offsetX: 0, offsetY: 1, blurRadius: 2, spreadRadius: 0, color: packRgba(255, 255, 255, 48), inset: true),
      ]),
    ),
    2: (
      VisualTable.backgroundFillResourceKind,
      encodeLinearBackgroundFill(135, <(double, int)>[
        (0.0, packRgba(37, 99, 235)),
        (1.0, packRgba(124, 58, 237)),
      ]),
    ),
    3: (
      VisualTable.backgroundFillResourceKind,
      encodeRadialBackgroundFill(0.35, 0.35, 0.9, <(double, int)>[
        (0.0, packRgba(16, 185, 129)),
        (1.0, packRgba(15, 118, 110)),
      ]),
    ),
  };

  final cols = math.max(1, math.sqrt(count).ceil());
  final cellW = 1240.0 / cols;
  final cellH = 680.0 / ((count + cols - 1) ~/ cols);
  final dirtyStride = dirtyFraction > 0 ? math.max(1, (1.0 / dirtyFraction).round()) : 0;

  var created = 1; // root
  var cardIdx = 0;
  while (created < count) {
    final row = cardIdx ~/ cols;
    final col = cardIdx % cols;
    final dirty = frameTick > 0 && dirtyStride > 0 && (cardIdx % dirtyStride == 0);
    final shift = dirty ? ((frameTick % 7) + 1) * 1.5 : 0.0;
    final x = 20.0 + col * cellW + shift;
    final y = 20.0 + row * cellH;
    final w = math.max(16.0, cellW - 6.0);
    final h = math.max(14.0, cellH - 6.0);

    final card = b.node(Rect.fromLTWH(x, y, w, h), parent: root);
    created++;
    b.f32(visualShape, card, VisualTable.borderRadius, 8.0);

    switch (cardIdx % 4) {
      case 0:
        b
          ..bits(visualShape, card, VisualTable.backgroundFill, 2)
          ..bits(visualShape, card, VisualTable.boxShadows, 1);
      case 1:
        b
          ..bits(visualShape, card, VisualTable.backgroundFill, 3)
          ..bits(visualShape, card, VisualTable.overflowX, NvOverflow.hidden)
          ..bits(visualShape, card, VisualTable.overflowY, NvOverflow.hidden);
      case 2:
        final shade = dirty ? ((cardIdx * 29 + frameTick * 17) & 0x7F) + 80 : ((cardIdx * 17) & 0x7F) + 40;
        b
          ..bits(visualShape, card, VisualTable.background, packRgba(shade, 60, 120))
          ..f32(visualShape, card, VisualTable.borderWidth, 1.0)
          ..bits(visualShape, card, VisualTable.borderColor, packRgba(148, 163, 184, 180))
          ..bits(visualShape, card, VisualTable.boxShadows, 1);
      default:
        b
          ..bits(visualShape, card, VisualTable.background, packRgba(30, 41, 59))
          ..bits(visualShape, card, VisualTable.overflowX, NvOverflow.hidden)
          ..bits(visualShape, card, VisualTable.overflowY, NvOverflow.hidden)
          ..f32(transformShape, card, TransformTable.translateX, dirty ? 3.0 : 1.0)
          ..f32(transformShape, card, TransformTable.rotateDeg, dirty ? 2.5 : 0.0);
    }

    if (created < count) {
      final label = b.node(Rect.fromLTWH(x + 4, y + 2, math.max(8.0, w - 8), math.max(10.0, h - 4)), parent: card);
      created++;
      b.str(textShape, label, TextTable.text, dirty ? 'N$cardIdx#$frameTick' : 'N$cardIdx');
    }
    cardIdx++;
  }

  final tree = b.tree(frameId: Key64(frameTick + 1, 0), sceneEpoch: 1);
  return _RichSceneFixture(tree, InMemorySceneResources(payloads), created);
}

void _recordPaint(NvScenePainter painter, NvSceneTree tree, NvSceneResources resources) {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  painter.paint(canvas, tree, Offset.zero, resources: resources);
  recorder.endRecording().dispose();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('Flutter paint & libnv_runtime scene-sync benchmark (100 / 1,000 nodes + live runtime)', () {
    final envIters = int.tryParse(Platform.environment['NV_BENCH_ITERS'] ?? '');
    final iters = (envIters != null && envIters > 0) ? envIters : 10;
    final warmup = math.min(3, iters);
    final results = <_BenchResult>[];

    for (final nodeCount in const <int>[100, 1000]) {
      final base = _buildRichScene(nodeCount);
      expect(base.nodeCount, nodeCount);

      // Cold first-frame paint (fresh NvScenePainter with empty text layout & slot cache).
      results.add(_measure('paint_${nodeCount}_cold', nodeCount, math.max(3, iters ~/ 2), 1, (_) {
        final cold = NvScenePainter();
        _recordPaint(cold, base.tree, base.resources);
        cold.dispose();
      }));

      // Warm steady-state paint (reused NvScenePainter with warm TextPainter & slot caches).
      final warmPainter = NvScenePainter();
      results.add(_measure('paint_${nodeCount}_warm', nodeCount, iters, warmup, (_) {
        _recordPaint(warmPainter, base.tree, base.resources);
      }));

      // Incremental dirty/moved frames (5% of nodes moved/recolored/relabeled per frame).
      final dirtyFrames = List<_RichSceneFixture>.generate(
        iters + warmup,
        (i) => _buildRichScene(nodeCount, frameTick: i + 1, dirtyFraction: 0.05),
      );
      var dirtyCursor = 0;
      results.add(_measure('paint_${nodeCount}_dirty_moved', nodeCount, iters, warmup, (_) {
        final f = dirtyFrames[dirtyCursor++ % dirtyFrames.length];
        _recordPaint(warmPainter, f.tree, f.resources);
      }));
      warmPainter.dispose();
    }

    // Live `libnv_runtime` + kitchen-sink scene sync (`tickEx` + `withTree` + `NvScenePainter.paint`).
    final controller = openKitchenSink();
    final livePainter = NvScenePainter();
    try {
      controller.setViewport(const Size(900, 1200), 2.0);
      for (var i = 0; i < 4; i++) {
        controller.tick(0.016);
      }
      final liveNodes = controller.session.metrics().liveNodes;
      expect(liveNodes, greaterThan(50));

      final scrollerId = controller.withTree((t) {
        for (var i = 1; i < t.s.nodeCapacity; i++) {
          if (t.s.isLive(i) && t.isScrollContainer(i) && !t.isDisplayNone(i)) {
            return t.s.nodeId(i);
          }
        }
        return 0;
      });
      expect(scrollerId, isNot(0));

      results.add(_measure('live_runtime_sync_paint_warm', liveNodes, iters, warmup, (_) {
        controller.withTree((tree) => _recordPaint(livePainter, tree, controller.resources));
      }));

      results.add(_measure('live_runtime_scroll_tick_paint', liveNodes, iters, warmup, (iter) {
        final dy = (iter.isEven ? 16.0 : -16.0);
        controller.dispatchWheel(scrollerId, Offset(0, dy));
        controller.tick(0.016);
        controller.withTree((tree) => _recordPaint(livePainter, tree, controller.resources));
      }));
    } finally {
      livePainter.dispose();
      controller.dispose();
    }

    // Emit structured summary table + JSON line for automated benchmark harvesting.
    final buf = StringBuffer('\n[nv_flutter_bench] scenario                          nodes   iters   mean_us    p50_us    p95_us\n');
    for (final r in results) {
      expect(r.meanUs.isFinite && r.meanUs > 0, isTrue, reason: '${r.scenario} recorded valid positive latency');
      expect(r.p95Us >= r.p50Us && r.p50Us >= r.minUs && r.maxUs >= r.p95Us, isTrue);
      buf.writeln(
        '[nv_flutter_bench] ${r.scenario.padRight(33)} ${r.nodes.toString().padLeft(5)} ${r.iters.toString().padLeft(7)} '
        '${r.meanUs.toStringAsFixed(1).padLeft(9)} ${r.p50Us.toStringAsFixed(1).padLeft(9)} ${r.p95Us.toStringAsFixed(1).padLeft(9)}',
      );
    }
    buf.writeln('[nv_flutter_bench_json] ${jsonEncode(<String, Object>{'benchmarks': results.map((r) => r.toJson()).toList()})}');
    // ignore: avoid_print
    print(buf.toString());
  });
}
