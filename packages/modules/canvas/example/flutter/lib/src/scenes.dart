/// Encodes every interactive Canvas showcase scene into a validated flat `nv.res.draw_list`
/// word buffer for [NvCanvasTablePainter] and [NvDrawListPainter].
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show Size;

import 'draw_list_encoder.dart';
import 'state.dart';

/// Builds the exact 12-op, 68-word (`272`-byte) canonical 96x96 cross-host parity fixture.
(Uint8List, DrawListMetrics) encodeCanonicalParity96x96() {
  final enc = DrawListEncoder();
  _emitCanonicalParity96x96(enc);
  return enc.finish();
}

/// Encodes the active [ShowcaseScene] for [config] at [size].
(Uint8List, DrawListMetrics) encodeShowcaseScene(
  CanvasShowcaseConfig config, [
  Size size = CanvasShowcaseConfig.defaultStageSize,
]) {
  final w = math.max(1.0, (size.width.isFinite && size.width > 0) ? size.width : CanvasShowcaseConfig.defaultStageSize.width);
  final h = math.max(1.0, (size.height.isFinite && size.height > 0) ? size.height : CanvasShowcaseConfig.defaultStageSize.height);
  final enc = DrawListEncoder();
  final colors = config.palette.colors;
  switch (config.scene) {
    case ShowcaseScene.primitives:
      _paintPrimitives(enc, w, h, colors, config);
    case ShowcaseScene.telemetry:
      _paintTelemetry(enc, w, h, colors, config);
    case ShowcaseScene.clipStack:
      _paintClipStack(enc, w, h, colors, config);
    case ShowcaseScene.parity96:
      _paintParity(enc, w, h, colors, config);
  }
  return enc.finish();
}

(double, double) _scaled(double x, double y, double width, double height, double zoom) {
  final cx = width * 0.5;
  final cy = height * 0.5;
  return (cx + (x - cx) * zoom, cy + (y - cy) * zoom);
}

void _paintGrid(DrawListEncoder p, double width, double height, int color) {
  const step = 40.0;
  for (var x = step; x < width; x += step) {
    p.strokeLine(x, 8.0, x, height - 8.0, 1.0, color);
  }
  for (var y = step; y < height; y += step) {
    p.strokeLine(8.0, y, width - 8.0, y, 1.0, color);
  }
}

void _paintSteppedGradientBar(
  DrawListEncoder p,
  double x,
  double y,
  double width,
  double height,
  (int, int, int) start,
  (int, int, int) end, {
  int steps = 12,
}) {
  if (steps <= 0 || width <= 0 || height <= 0) {
    return;
  }
  final bandW = width / steps;
  for (var i = 0; i < steps; i++) {
    final t = steps == 1 ? 0.0 : i / (steps - 1);
    final r = (start.$1 + (end.$1 - start.$1) * t).round();
    final g = (start.$2 + (end.$2 - start.$2) * t).round();
    final b = (start.$3 + (end.$3 - start.$3) * t).round();
    p.fillRect(x + i * bandW, y, bandW + 0.5, height, packRgba(r, g, b));
  }
}

void _paintPrimitives(
  DrawListEncoder p,
  double width,
  double height,
  PaletteColors colors,
  CanvasShowcaseConfig config,
) {
  final zoom = config.zoom.scale;
  final wash = colors.wash(config.clampedWashOpacity);
  final shift = (config.phaseStep % 8) * 10.0;

  p.clear(colors.backdrop);
  _paintGrid(p, width, height, colors.grid);

  if (config.clipEnabled) {
    final insetX = width * 0.14;
    final insetY = height * 0.14;
    p.clipRect(insetX, insetY, math.max(1.0, width - insetX * 2.0), math.max(1.0, height - insetY * 2.0));
  }

  final (rx, ry) = _scaled(36.0, 28.0, width, height, zoom);
  p.fillRect(rx, ry, 140.0 * zoom, 84.0 * zoom, colors.surface);
  _paintSteppedGradientBar(
    p,
    rx + 10.0 * zoom,
    ry + 10.0 * zoom,
    120.0 * zoom,
    18.0 * zoom,
    colors.gradientStart,
    colors.gradientEnd,
  );
  p.fillRect(rx + 22.0 * zoom, ry + 34.0 * zoom, 132.0 * zoom, 46.0 * zoom, wash);

  final (cardX, cardY) = _scaled(208.0, 26.0, width, height, zoom);
  p
    ..fillRoundedRect(cardX, cardY, 196.0 * zoom, 104.0 * zoom, 14.0 * zoom, colors.secondary)
    ..fillRoundedRect(
      cardX + 14.0 * zoom,
      cardY + 16.0 * zoom,
      (96.0 + shift * 0.6) * zoom,
      24.0 * zoom,
      8.0 * zoom,
      colors.accent,
    );

  // Rotated diamond polygon path demonstrating affine coordinate transform.
  final angle = config.phaseStep * 0.35;
  final cosA = math.cos(angle);
  final sinA = math.sin(angle);
  final polyCx = cardX + 152.0 * zoom;
  final polyCy = cardY + 68.0 * zoom;
  const basePoly = <(double, double)>[(0, -22), (22, 0), (0, 22), (-22, 0), (0, -22)];
  final transformed = <(double, double)>[
    for (final (lx, ly) in basePoly)
      (polyCx + (lx * zoom) * cosA - (ly * zoom) * sinA, polyCy + (lx * zoom) * sinA + (ly * zoom) * cosA),
  ];
  p.strokePolyline(transformed, 2.5 * zoom, colors.accent);

  final (cx, cy) = _scaled(516.0, 92.0, width, height, zoom);
  p
    ..fillCircle(cx, cy, (46.0 + (config.phaseStep % 4) * 3.0) * zoom, wash)
    ..fillCircle(cx, cy, 30.0 * zoom, colors.primary)
    ..fillCircle(cx + 12.0 * zoom, cy - 10.0 * zoom, 10.0 * zoom, colors.accent);

  final wave = <(double, double)>[];
  for (var idx = 0; idx < 8; idx++) {
    final t = idx.toDouble();
    final phase = t * 0.85 + config.phaseStep * 0.65;
    final bx = 42.0 + t * 78.0;
    final by = 202.0 + math.sin(phase) * 34.0;
    wave.add(_scaled(bx, by, width, height, zoom));
  }
  p.strokePolyline(wave, 3.0 * zoom, colors.primary);
  for (final pt in wave) {
    p.strokePolyline(<(double, double)>[pt], 7.0 * zoom, colors.accent);
  }

  final (lx0, ly0) = _scaled(36.0, 252.0, width, height, zoom);
  final (lx1, ly1) = _scaled(604.0, 252.0, width, height, zoom);
  p.strokeLine(lx0, ly0, lx1, ly1, 2.0 * zoom, colors.secondary);

  if (config.clipEnabled) {
    p
      ..restoreClip()
      ..fillRect(12.0, 12.0, 16.0, 16.0, colors.accent);
  }
}

void _paintTelemetry(
  DrawListEncoder p,
  double width,
  double height,
  PaletteColors colors,
  CanvasShowcaseConfig config,
) {
  final zoom = config.zoom.scale;
  final samples = <double>[
    for (var i = 0; i < 24; i++)
      50.0 + math.sin((i + config.phaseStep) * 0.45) * 28.0 * zoom + math.cos((i + config.phaseStep) * 0.45 * 0.37) * 14.0,
  ];
  _paintSparkline(
    p,
    samples,
    width,
    height,
    colors.primary,
    colors.backdrop,
    colors.wash(config.clampedWashOpacity),
  );
  if (config.clipEnabled) {
    final clipY = math.min(24.0, height * 0.2);
    p.clipRect(width * 0.2, clipY, math.max(1.0, width * 0.6), math.max(1.0, height - clipY * 2.0));
  }
  for (var band = 0; band < 4; band++) {
    final bx = 64.0 + band * 140.0 + (config.phaseStep % 5) * 8.0;
    final by = 52.0 + band * 44.0;
    p.fillCircle(bx, by, 7.0 * zoom, colors.accent);
  }
  if (config.clipEnabled) {
    p.restoreClip();
  }
}

void _paintSparkline(
  DrawListEncoder p,
  List<double> samples,
  double width,
  double height,
  int strokeColor,
  int backgroundColor,
  int peakBarColor,
) {
  final padX = (width * 0.04).clamp(4.0, 12.0).toDouble();
  final padY = (height * 0.14).clamp(4.0, 12.0).toDouble();
  final plotW = math.max(1.0, width - padX * 2.0);
  final plotH = math.max(1.0, height - padY * 2.0);
  final gridColor = packRgba(148, 163, 184, 52);
  final baselineColor = packRgba(148, 163, 184, 90);

  p
    ..clear(packRgba(0, 0, 0, 0))
    ..fillRoundedRect(0.0, 0.0, width, height, math.min(8.0, height * 0.25), backgroundColor)
    ..clipRect(1.0, 1.0, math.max(1.0, width - 2.0), math.max(1.0, height - 2.0));

  final midY = padY + plotH * 0.5;
  p
    ..strokeLine(padX, padY, padX + plotW, padY, 1.0, gridColor)
    ..strokeLine(padX, midY, padX + plotW, midY, 1.0, gridColor)
    ..strokeLine(padX, padY + plotH, padX + plotW, padY + plotH, 1.0, baselineColor);

  final finite = samples.where((v) => v.isFinite).toList();
  if (finite.length < 2) {
    p.restoreClip();
    return;
  }
  var minV = finite.first;
  var maxV = finite.first;
  for (final v in finite) {
    if (v < minV) minV = v;
    if (v > maxV) maxV = v;
  }
  final span = maxV - minV;
  final denom = (finite.length - 1).toDouble();
  final points = <(double, double)>[];
  for (var i = 0; i < finite.length; i++) {
    final t = i / denom;
    final norm = span.abs() <= 1e-6 ? 0.5 : ((finite[i] - minV) / span).clamp(0.0, 1.0).toDouble();
    points.add((padX + t * plotW, padY + (1.0 - norm) * plotH));
  }
  final last = points.last;
  final barW = (plotW / finite.length).clamp(3.0, 10.0).toDouble();
  final barH = math.max(2.0, padY + plotH - last.$2);
  p
    ..fillRect(math.max(padX, last.$1 - barW * 0.5), last.$2, barW, barH, peakBarColor)
    ..strokePolyline(points, 2.0, strokeColor)
    ..fillCircle(last.$1, last.$2, 3.5, strokeColor)
    ..restoreClip();
}

void _paintClipStack(
  DrawListEncoder p,
  double width,
  double height,
  PaletteColors colors,
  CanvasShowcaseConfig config,
) {
  final zoom = config.zoom.scale;
  final offset = (config.phaseStep % 6) * 12.0;
  final wash = colors.wash(config.clampedWashOpacity);

  p.clear(colors.backdrop);

  final pad1 = (24.0 / zoom).clamp(10.0, 60.0).toDouble();
  p
    ..clipRect(pad1, pad1, math.max(1.0, width - pad1 * 2.0), math.max(1.0, height - pad1 * 2.0))
    ..fillRect(0.0, 0.0, width, height, colors.surface);
  for (var i = 0; i < 14; i++) {
    final x = -40.0 + i * 52.0 + offset;
    p.strokeLine(x, 0.0, x + 120.0, height, 2.0, colors.grid);
  }

  final extra = config.clipEnabled ? 46.0 : 22.0;
  final pad2 = pad1 + extra;
  p
    ..clipRect(pad2, pad2, math.max(1.0, width - pad2 * 2.0), math.max(1.0, height - pad2 * 2.0))
    ..fillRoundedRect(0.0, 0.0, width, height, 20.0, wash)
    ..fillCircle(width * 0.5, height * 0.5, 96.0 * zoom, colors.primary)
    ..fillCircle(width * 0.5 + (offset - 24.0), height * 0.5, 46.0 * zoom, colors.secondary)
    ..restoreClip()
    ..fillRoundedRect(pad1 + 10.0, pad1 + 10.0, 56.0, 22.0, 6.0, colors.accent)
    ..restoreClip()
    ..fillRect(4.0, 4.0, 12.0, 12.0, colors.primary)
    ..fillRect(width - 16.0, height - 16.0, 12.0, 12.0, colors.accent);
}

void _paintParity(
  DrawListEncoder p,
  double width,
  double height,
  PaletteColors colors,
  CanvasShowcaseConfig config,
) {
  _emitCanonicalParity96x96(p);
  const x0 = 112.0;
  final panelW = math.max(1.0, width - x0 - 16.0);
  final panelH = math.max(1.0, height - 32.0);
  if (config.clipEnabled) {
    p.clipRect(x0, 16.0, panelW, panelH);
  }
  p.fillRoundedRect(x0, 16.0, panelW, panelH, 12.0, colors.surface);
  const barCount = 6;
  final zoom = config.zoom.scale;
  final slotW = math.max(1.0, panelW - 40.0) / barCount;
  final maxBarH = math.max(1.0, height - 64.0);
  final minBarH = math.min(18.0, maxBarH);
  for (var i = 0; i < barCount; i++) {
    final bx = x0 + 20.0 + i * slotW;
    final phaseH = 36.0 + ((i + config.phaseStep) % 6) * 26.0;
    final bh = (phaseH * zoom).clamp(minBarH, maxBarH).toDouble();
    final by = height - 28.0 - bh;
    final col = i.isEven ? colors.primary : colors.secondary;
    p.fillRoundedRect(bx, by, math.min(34.0, math.max(1.0, slotW - 4.0)), bh, 6.0, col);
  }
  if (config.clipEnabled) {
    p.restoreClip();
  }
}

void _emitCanonicalParity96x96(DrawListEncoder p) {
  p
    ..clear(packRgba(10, 20, 30))
    ..fillRect(4, 4, 24, 24, packRgba(220, 38, 38))
    ..fillRoundedRect(34, 4, 24, 24, 6, packRgba(16, 185, 129))
    ..fillCircle(76, 16, 10, packRgba(37, 99, 235))
    ..fillRect(4, 30, 24, 8, packRgba(255, 255, 255, 128))
    ..strokeLine(4, 42, 92, 42, 4, packRgba(245, 158, 11))
    ..strokePolyline(const <(double, double)>[(6, 62), (48, 52), (90, 62)], 4, packRgba(236, 72, 153))
    ..strokePolyline(const <(double, double)>[(84, 80)], 6, packRgba(251, 146, 60))
    ..clipRect(10, 70, 30, 20)
    ..fillRect(0, 70, 70, 20, packRgba(255, 255, 255))
    ..restoreClip()
    ..fillRect(52, 74, 16, 12, packRgba(56, 189, 248));
}
