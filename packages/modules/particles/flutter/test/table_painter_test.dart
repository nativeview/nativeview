import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_particles_flutter/nativeview_particles_flutter.dart';

final _particlesShape = TableShape(
  ParticlesTable.key,
  ParticlesTable.words,
  !ParticlesTable.dense,
  ParticlesTable.defaults,
);

NvSceneTree _particlesScene({
  int burstSeq = 1,
  int count = 80,
  int lifetimeMs = 450,
  int shape = NvParticleShape.confetti,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 320, 240));
  final emitter = b.node(const Rect.fromLTWH(0, 0, 320, 240), parent: root);
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(15, 23, 42))
    ..pinSlot(_particlesShape, 30)
    ..bits(_particlesShape, emitter, ParticlesTable.shape, shape)
    ..bits(_particlesShape, emitter, ParticlesTable.burstSeq, burstSeq)
    ..bits(_particlesShape, emitter, ParticlesTable.count, count)
    ..bits(_particlesShape, emitter, ParticlesTable.lifetimeMs, lifetimeMs)
    ..primarySlot(emitter, 30);
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvParticlesTablePainter renders visible confetti mid-burst and returns idle at 0 Hz',
      () async {
    var clockMicros = 0;
    final painter = NvParticlesTablePainter(
      nowMicros: () => clockMicros,
      liveTickerEnabled: false,
    );
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
    addTearDown(() {
      scenePainter.dispose();
    });

    final scene = _particlesScene(burstSeq: 1, count: 96, lifetimeMs: 450);

    Future<int> renderAndCountLit({String? savePngPath}) async {
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      scenePainter.paint(canvas, scene, Offset.zero);
      final pic = recorder.endRecording();
      final img = await pic.toImage(320, 240);
      if (savePngPath != null) {
        final png = await img.toByteData(format: ui.ImageByteFormat.png);
        if (png != null) {
          File(savePngPath).writeAsBytesSync(png.buffer.asUint8List());
        }
      }
      final data = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      img.dispose();
      pic.dispose();
      final bytes = data!.buffer.asUint8List();
      var lit = 0;
      for (var i = 0; i < bytes.length; i += 4) {
        // Count pixels differing from slate background (15, 23, 42).
        if ((bytes[i] - 15).abs() > 20 ||
            (bytes[i + 1] - 23).abs() > 20 ||
            (bytes[i + 2] - 42).abs() > 20) {
          lit++;
        }
      }
      return lit;
    }

    // Step 4 frames into the burst so confetti spreads out visibly.
    var midLit = 0;
    final shotPath = Platform.environment['NV_PARTICLES_FLUTTER_SHOT'];
    for (var f = 0; f < 5; f++) {
      clockMicros += 16000;
      midLit = await renderAndCountLit(savePngPath: f == 4 ? shotPath : null);
    }
    expect(midLit, greaterThan(200), reason: 'Confetti burst must render visible pixels');
    expect(painter.hasActiveEmitters, isTrue);

    // Step well past 450ms lifetime -> returns to 0 Hz idle.
    for (var i = 0; i < 45; i++) {
      clockMicros += 25000;
      await renderAndCountLit();
    }
    expect(painter.activeParticleCount(2), 0);
    expect(painter.hasActiveEmitters, isFalse);
  });
}
