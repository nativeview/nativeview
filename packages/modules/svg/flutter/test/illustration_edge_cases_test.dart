import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'src/stream_builder.dart';

Future<Uint8List> _rasterizeOnBlack(int w, int h, Uint8List bytes, {Rect? target}) => rasterize(w, h, (c) {
      c.drawColor(const Color(0xFF000000), BlendMode.src);
      final saves = c.getSaveCount();
      NvSvgPicturePainter().paint(c, target ?? Rect.fromLTWH(0, 0, w.toDouble(), h.toDouble()), bytes);
      expect(c.getSaveCount(), saves, reason: 'canvas save count must stay balanced');
    });

void main() {
  test('degenerate linear and radial gradients fall back to last stop; origin-centered conical works', () async {
    final degenLin = (SvgStreamBuilder(40, 40)
          ..linearGradient(
            x1: 20, y1: 20, x2: 20, y2: 20,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(0, 200, 100))],
          )
          ..rect(0, 0, 40, 40)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    expect(pixelAt(await _rasterizeOnBlack(40, 40, degenLin), 40, 20, 20), (0, 200, 100, 255));

    final degenRad = (SvgStreamBuilder(40, 40)
          ..radialGradient(
            cx: 20, cy: 20, r: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(20, 180, 240))],
          )
          ..rect(0, 0, 40, 40)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    expect(pixelAt(await _rasterizeOnBlack(40, 40, degenRad), 40, 20, 20), (20, 180, 240, 255));

    // Origin-centered two-point conical gradient (cx=cy=fx=fy=0, fr>0) translated to (50,50)
    // exercises the dart:ui Offset.zero assertion workaround.
    final originConical = (SvgStreamBuilder(100, 100)
          ..radialGradient(
            cx: 0, cy: 0, r: 40, fx: 0, fy: 0, fr: 10,
            e: 50, f: 50,
            stops: [(0.0, packRgba(255, 255, 0)), (1.0, packRgba(0, 0, 255))],
          )
          ..rect(0, 0, 100, 100)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient))
        .build();
    final oPx = await _rasterizeOnBlack(100, 100, originConical);
    expect(pixelAt(oPx, 100, 50, 50), (255, 255, 0, 255));
    expect(pixelAt(oPx, 100, 95, 50), (0, 0, 255, 255));
  });

  test('negative dashOffset and multi-contour dashed strokes wrap and reset per contour', () async {
    // Pattern [12 on, 8 off], total 20; offset = -6 shifts right by 6 => off [0..6], on [6..18], off [18..26].
    final negDash = (SvgStreamBuilder(100, 60)
          ..dash([(12.0, 8.0)], offset: -6.0)
          ..moveTo(0, 15)
          ..lineTo(100, 15)
          ..moveTo(0, 45)
          ..lineTo(100, 45)
          ..paintPath(
            flags: nvSvgPaintStroke | nvSvgPaintStrokeCapButt,
            stroke: packRgba(255, 0, 0),
            strokeWidth: 8.0,
          ))
        .build();
    final px = await rasterize(100, 60, (c) => NvSvgPicturePainter().paint(c, const Rect.fromLTWH(0, 0, 100, 60), negDash));
    for (final y in [15, 45]) {
      expect(pixelAt(px, 100, 3, y).$4, 0, reason: 'y=$y x=3 must be transparent gap');
      expect(pixelAt(px, 100, 12, y), (255, 0, 0, 255), reason: 'y=$y x=12 must be painted dash');
      expect(pixelAt(px, 100, 22, y).$4, 0, reason: 'y=$y x=22 must be transparent gap');
    }
  });

  test('combined blur + drop-shadow + opacity, nested shadow layers, and viewport clipping', () async {
    // Crisp shadow (sigma=0) inside outer opacity=0.5 layer.
    final crispNested = (SvgStreamBuilder(100, 100)
          ..pushLayer(opacity: 0.5)
          ..pushLayer(shadowDx: 12, shadowDy: 12, shadowSigma: 0, shadowColor: packRgba(0, 255, 0))
          ..rect(20, 20, 40, 40)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 0, 0))
          ..popLayer()
          ..popLayer())
        .build();
    final cnPx = await _rasterizeOnBlack(100, 100, crispNested);
    expect((pixelAt(cnPx, 100, 40, 40).$1 - 128).abs(), lessThanOrEqualTo(4));
    expect(pixelAt(cnPx, 100, 40, 40).$2, 0);
    expect((pixelAt(cnPx, 100, 66, 66).$2 - 128).abs(), lessThanOrEqualTo(4));
    expect(pixelAt(cnPx, 100, 66, 66).$1, 0);

    // Combined opacity + blur + drop-shadow on one layer (SVG order: blur -> drop_shadow -> opacity).
    final combined = (SvgStreamBuilder(100, 100)
          ..pushLayer(
            opacity: 0.75,
            blurSigma: 2.0,
            shadowDx: 10,
            shadowDy: 10,
            shadowSigma: 2.5,
            shadowColor: packRgba(0, 255, 0, 220),
          )
          ..rect(25, 25, 36, 36)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 0, 0))
          ..popLayer())
        .build();
    final cPx = await _rasterizeOnBlack(100, 100, combined);
    expect((pixelAt(cPx, 100, 43, 43).$1 - 191).abs(), lessThanOrEqualTo(10));
    expect(pixelAt(cPx, 100, 23, 43).$1, greaterThan(20), reason: 'blurred left halo');
    expect(pixelAt(cPx, 100, 65, 65).$2, greaterThan(70), reason: 'green drop shadow of blurred shape');

    // Overflowing shadow is clipped to target SVG rect (matching Web overflow:hidden and Skia).
    final overflow = (SvgStreamBuilder(100, 100)
          ..pushLayer(shadowDx: 20, shadowDy: 0, shadowSigma: 4, shadowColor: packRgba(255, 0, 0))
          ..rect(70, 20, 30, 60)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(0, 0, 255))
          ..popLayer())
        .build();
    final oPx = await _rasterizeOnBlack(200, 200, overflow, target: const Rect.fromLTWH(0, 0, 160, 160));
    expect(pixelAt(oPx, 200, 130, 80), (0, 0, 255, 255));
    expect(pixelAt(oPx, 200, 170, 80), (0, 0, 0, 255), reason: 'shadow must stay clipped to SVG rect');
  });

  test('state isolation prevents alpha, gradient, and dash leaks; unbalanced scopes unwind cleanly', () async {
    final isolated = (SvgStreamBuilder(100, 100)
          // Shape 1: semi-transparent solid fill (alpha 64) + dashed gradient stroke.
          ..linearGradient(
            slot: nvSvgGradientSlotStroke,
            x1: 0, y1: 0, x2: 100, y2: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(255, 0, 0))],
          )
          ..dash([(4.0, 4.0)])
          ..rect(0, 0, 25, 25)
          ..paintPath(
            flags: nvSvgPaintFill | nvSvgPaintStroke | nvSvgPaintStrokeGradient,
            fill: packRgba(0, 0, 255, 64),
            strokeWidth: 4.0,
          )
          // Shape 2: opaque red gradient fill must NOT inherit alpha 64 from Shape 1.
          ..linearGradient(
            x1: 0, y1: 0, x2: 100, y2: 0,
            stops: [(0.0, packRgba(255, 0, 0)), (1.0, packRgba(255, 0, 0))],
          )
          ..rect(30, 0, 30, 30)
          ..paintPath(flags: nvSvgPaintFill | nvSvgPaintFillGradient)
          // Shape 3: solid green fill + solid yellow un-dashed stroke must NOT inherit gradient or dash.
          ..rect(0, 50, 90, 20)
          ..paintPath(
            flags: nvSvgPaintFill | nvSvgPaintStroke | nvSvgPaintStrokeCapButt,
            fill: packRgba(0, 255, 0),
            stroke: packRgba(255, 255, 0),
            strokeWidth: 6.0,
          ))
        .build();
    final px = await _rasterizeOnBlack(100, 100, isolated);
    expect(pixelAt(px, 100, 45, 15), (255, 0, 0, 255), reason: 'opaque gradient not dimmed by prior alpha');
    expect(pixelAt(px, 100, 45, 60), (0, 255, 0, 255), reason: 'solid green did not inherit gradient');
    for (var x = 10; x <= 80; x += 3) {
      expect(pixelAt(px, 100, x, 49), (255, 255, 0, 255), reason: 'un-dashed stroke clean at x=$x');
    }

    // Unbalanced PushClip + PushLayer (both shadow and direct) unwind without corrupting canvas saveCount.
    final unbalanced = (SvgStreamBuilder(100, 100)
          ..rect(10, 10, 80, 80)
          ..pushClip()
          ..pushLayer(opacity: 0.8)
          ..pushLayer(shadowDx: 4, shadowDy: 4, shadowSigma: 2, shadowColor: packRgba(255, 0, 0))
          ..rect(20, 20, 40, 40)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(0, 255, 0)))
        .build();
    final uPx = await _rasterizeOnBlack(100, 100, unbalanced);
    expect(pixelAt(uPx, 100, 40, 40).$2, greaterThan(150));
  });

  test('extreme blur and shadow sigmas clamp safely to nvSvgMaxFilterSigma', () async {
    final hugeBlur = (SvgStreamBuilder(60, 60)
          ..pushLayer(blurSigma: 1e6)
          ..rect(15, 15, 30, 30)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 0, 0))
          ..popLayer())
        .build();
    final hugeShadow = (SvgStreamBuilder(60, 60)
          ..pushLayer(blurSigma: 1e6, shadowDx: 4, shadowDy: 4, shadowSigma: 1e6, shadowColor: packRgba(0, 255, 0))
          ..rect(15, 15, 30, 30)
          ..paintPath(flags: nvSvgPaintFill, fill: packRgba(255, 0, 0))
          ..popLayer())
        .build();
    // Must complete without DoS/exception and leave canvas save stack balanced.
    expect((await _rasterizeOnBlack(60, 60, hugeBlur)).length, 60 * 60 * 4);
    expect((await _rasterizeOnBlack(60, 60, hugeShadow)).length, 60 * 60 * 4);
  });
}
