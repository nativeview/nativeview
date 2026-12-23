/// Opt-in [NvTablePainter] for `nv.slider` ([SliderTable]) painting a horizontal (LTR/RTL) or
/// vertical rounded rail clamped to `[thumbR, extent - thumbR]`, active fill segment, and circular
/// thumb on Flutter's [Canvas] when no live [NvSliderFlutterOverlay] widget is mounted, deferring
/// cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

import 'resolve.dart';

/// `nv.slider` (`packages/modules/slider`): paints a rounded rail + fill + thumb matching
/// `nativeview-slider-skia`, honoring `tint`, `Visual.background`, RTL horizontal mirroring,
/// clamped `[thumbR, extent - thumbR]` rail bounds, and single-`saveLayer` disabled dimming.
final class NvSliderTablePainter extends NvTablePainter {
  NvSliderTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeWidth = 1.0
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => SliderTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !tree.hasVisualChildren(index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, SliderTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (ctx.tree.hasVisualChildren(index)) {
      return;
    }

    final decoded = decodeSliderNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final frac = sliderFraction(decoded.value, decoded.min, decoded.max);

    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // isolate implicit disabled dimming in a single `saveLayer` so rail + thumb never double-blend.
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;

    final w = rect.width;
    final h = rect.height;
    final thumbD = math.min(NvSliderPolicy.sliderThumbDiameterPx.toDouble(), math.min(w, h));
    final thumbR = math.max(1.0, thumbD * 0.5);
    final railThick = math.max(1.0, math.min(NvSliderPolicy.sliderRailThicknessPx.toDouble(), thumbD));
    final railR = railThick * 0.5;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = const Color.fromRGBO(0, 0, 0, nvSliderDisabledOpacity),
        );
      }
      try {
        if (decoded.isFluid) {
          paintFluidSliderCapsule(
            canvas: canvas,
            rect: rect,
            valueFraction: frac,
            neutralFraction: sliderNeutralFraction(decoded.neutralValue, decoded.min, decoded.max),
            tickCount: decoded.tickCount,
            vertical: decoded.vertical,
            isRtl: decoded.isRtl,
            activeT: 0.0,
            stretchPx: 0.0,
            activeColor: nvColor(st.activeRgba),
            trackColor: nvColor(st.trackRgba),
            fillPaint: _fill,
          );
          return;
        }

        final double thumbCx;
        final double thumbCy;
        if (decoded.vertical) {
          final cx = rect.left + w * 0.5;
          final railX = cx - railThick * 0.5;
          final railStart = rect.top + thumbR;
          final railEnd = rect.bottom - thumbR;
          final travel = math.max(0.0, railEnd - railStart);
          final cy = railStart + travel * (1.0 - frac);

          final inactiveH = (cy - railStart).clamp(0.0, travel);
          if (inactiveH > 0.0) {
            _fill.color = nvColor(st.trackRgba);
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(railX, railStart, railThick, inactiveH),
                Radius.circular(railR),
              ),
              _fill,
            );
          }
          final fillH = (railEnd - cy).clamp(0.0, travel);
          if (fillH > 0.0) {
            _fill.color = nvColor(st.activeRgba);
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(railX, cy, railThick, fillH),
                Radius.circular(railR),
              ),
              _fill,
            );
          }
          thumbCx = cx;
          thumbCy = cy;
        } else {
          final cy = rect.top + h * 0.5;
          final railY = cy - railThick * 0.5;
          final railStart = rect.left + thumbR;
          final railEnd = rect.right - thumbR;
          final travel = math.max(0.0, railEnd - railStart);
          final cx = decoded.isRtl ? (railEnd - travel * frac) : (railStart + travel * frac);

          if (decoded.isRtl) {
            final inactiveW = (cx - railStart).clamp(0.0, travel);
            if (inactiveW > 0.0) {
              _fill.color = nvColor(st.trackRgba);
              canvas.drawRRect(
                RRect.fromRectAndRadius(
                  Rect.fromLTWH(railStart, railY, inactiveW, railThick),
                  Radius.circular(railR),
                ),
                _fill,
              );
            }
            final fillW = (railEnd - cx).clamp(0.0, travel);
            if (fillW > 0.0) {
              _fill.color = nvColor(st.activeRgba);
              canvas.drawRRect(
                RRect.fromRectAndRadius(
                  Rect.fromLTWH(cx, railY, fillW, railThick),
                  Radius.circular(railR),
                ),
                _fill,
              );
            }
          } else {
            final inactiveW = (railEnd - cx).clamp(0.0, travel);
            if (inactiveW > 0.0) {
              _fill.color = nvColor(st.trackRgba);
              canvas.drawRRect(
                RRect.fromRectAndRadius(
                  Rect.fromLTWH(cx, railY, inactiveW, railThick),
                  Radius.circular(railR),
                ),
                _fill,
              );
            }
            final fillW = (cx - railStart).clamp(0.0, travel);
            if (fillW > 0.0) {
              _fill.color = nvColor(st.activeRgba);
              canvas.drawRRect(
                RRect.fromRectAndRadius(
                  Rect.fromLTWH(railStart, railY, fillW, railThick),
                  Radius.circular(railR),
                ),
                _fill,
              );
            }
          }
          thumbCx = cx;
          thumbCy = cy;
        }

        _fill.color = nvColor(st.thumbRgba);
        canvas.drawCircle(Offset(thumbCx, thumbCy), thumbR, _fill);
        if (thumbR > 2.0) {
          _stroke.color = nvColor(st.thumbBorderRgba);
          canvas.drawCircle(Offset(thumbCx, thumbCy), math.max(0.5, thumbR - 0.5), _stroke);
        }
      } finally {
        if (dimDisabled) {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}

/// Shared fluid capsule track painter used by both [NvSliderTablePainter] (resting headless canvas)
/// and [NvSliderFlutterOverlay] (animated live interactive widget).
void paintFluidSliderCapsule({
  required Canvas canvas,
  required Rect rect,
  required double valueFraction,
  required double? neutralFraction,
  required int tickCount,
  required bool vertical,
  required bool isRtl,
  required double activeT,
  required double stretchPx,
  required Color activeColor,
  required Color trackColor,
  required Paint fillPaint,
}) {
  final w = rect.width;
  final h = rect.height;
  if (w <= 0.0 || h <= 0.0) return;

  final limit = nvSliderFluidStretchLimit;
  final stretchRatio = limit > 0.0 ? (stretchPx / limit) : 0.0;
  final thick = fluidTrackThickness(
    nvSliderFluidRestThickness,
    nvSliderFluidExpandedThickness,
    activeT,
    stretchRatio,
  ).clamp(1.0, vertical ? w : h);
  final radius = thick * 0.5;

  final Rect trackRect;
  if (vertical) {
    final cx = rect.left + w * 0.5;
    var top = rect.top;
    var bottom = rect.bottom;
    if (stretchPx > 0.0) {
      top -= stretchPx;
    } else if (stretchPx < 0.0) {
      bottom -= stretchPx;
    }
    trackRect = Rect.fromLTRB(cx - radius, top, cx + radius, bottom);
  } else {
    final cy = rect.top + h * 0.5;
    var left = rect.left;
    var right = rect.right;
    if (isRtl) {
      if (stretchPx > 0.0) {
        left -= stretchPx;
      } else if (stretchPx < 0.0) {
        right -= stretchPx;
      }
    } else {
      if (stretchPx > 0.0) {
        right += stretchPx;
      } else if (stretchPx < 0.0) {
        left += stretchPx;
      }
    }
    trackRect = Rect.fromLTRB(left, cy - radius, right, cy + radius);
  }

  final capsule = RRect.fromRectAndRadius(trackRect, Radius.circular(radius));
  fillPaint.color = trackColor;
  canvas.drawRRect(capsule, fillPaint);

  final span = sliderFillSpan(valueFraction, neutralFraction);
  canvas.save();
  canvas.clipRRect(capsule);
  try {
    if (span.end > span.start) {
      final Rect fillRect;
      if (vertical) {
        final len = trackRect.height;
        final fTop = trackRect.bottom - len * span.end;
        final fBot = trackRect.bottom - len * span.start;
        fillRect = Rect.fromLTRB(trackRect.left, fTop, trackRect.right, fBot);
      } else {
        final len = trackRect.width;
        final fLeft = isRtl ? (trackRect.right - len * span.end) : (trackRect.left + len * span.start);
        final fRight = isRtl ? (trackRect.right - len * span.start) : (trackRect.left + len * span.end);
        fillRect = Rect.fromLTRB(fLeft, trackRect.top, fRight, trackRect.bottom);
      }
      fillPaint.color = activeColor;
      canvas.drawRect(fillRect, fillPaint);
    }

    if (tickCount >= 2) {
      final tickR = (nvSliderTickDiameter * 0.5).clamp(1.0, radius * 0.6);
      final inset = math.max(radius, tickR + 1.0);
      const onFill = Color(0xB4FFFFFF);
      const onTrack = Color(0x78475569);
      if (vertical) {
        final cx = trackRect.center.dx;
        final usable = math.max(0.0, trackRect.height - inset * 2.0);
        for (var i = 0; i < tickCount; i++) {
          final tf = sliderTickFraction(i, tickCount);
          final cy = trackRect.bottom - inset - usable * tf;
          final inside = tf >= span.start && tf <= span.end && span.end > span.start;
          fillPaint.color = inside ? onFill : onTrack;
          canvas.drawCircle(Offset(cx, cy), tickR, fillPaint);
        }
      } else {
        final cy = trackRect.center.dy;
        final usable = math.max(0.0, trackRect.width - inset * 2.0);
        for (var i = 0; i < tickCount; i++) {
          final tf = sliderTickFraction(i, tickCount);
          final cx = isRtl ? (trackRect.right - inset - usable * tf) : (trackRect.left + inset + usable * tf);
          final inside = tf >= span.start && tf <= span.end && span.end > span.start;
          fillPaint.color = inside ? onFill : onTrack;
          canvas.drawCircle(Offset(cx, cy), tickR, fillPaint);
        }
      }
    }
  } finally {
    canvas.restore();
  }
}
