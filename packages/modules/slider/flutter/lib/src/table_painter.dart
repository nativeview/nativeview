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
        final isDark = decoded.colorScheme == NvColorSchemeHint.dark;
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
            isDark: isDark,
            activeColor: nvColor(st.activeRgba),
            trackColor: nvColor(st.trackRgba),
            fillPaint: _fill,
          );
          return;
        }

        final neutralFrac = sliderNeutralFraction(decoded.neutralValue, decoded.min, decoded.max);
        final span = sliderFillSpan(frac, neutralFrac);
        final renderedTicks = math.min(decoded.tickCount, NvSliderPolicy.sliderMaxRenderedTicks);
        final double thumbCx;
        final double thumbCy;
        if (decoded.vertical) {
          final cx = rect.left + w * 0.5;
          final railX = cx - railThick * 0.5;
          final railStart = rect.top + thumbR;
          final railEnd = rect.bottom - thumbR;
          final travel = math.max(0.0, railEnd - railStart);
          final cy = railStart + travel * (1.0 - frac);

          if (travel > 0.0) {
            _fill.color = nvColor(st.trackRgba);
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(railX, railStart, railThick, travel),
                Radius.circular(railR),
              ),
              _fill,
            );
            if (span.end > span.start) {
              final fTop = railEnd - travel * span.end;
              final fBot = railEnd - travel * span.start;
              if (fBot > fTop) {
                _fill.color = nvColor(st.activeRgba);
                canvas.drawRRect(
                  RRect.fromRectAndRadius(
                    Rect.fromLTRB(railX, fTop, railX + railThick, fBot),
                    Radius.circular(railR),
                  ),
                  _fill,
                );
              }
            }
            if (renderedTicks >= 2) {
              final tickR = math.min(nvSliderTickDiameter * 0.5, railR * 0.85);
              if (tickR >= 0.5) {
                const onFill = Color(0xB4FFFFFF);
                const onTrack = Color(0x78475569);
                for (var i = 0; i < renderedTicks; i++) {
                  final tf = sliderTickFraction(i, renderedTicks);
                  final ty = railEnd - travel * tf;
                  final inside = tf >= span.start && tf <= span.end && span.end > span.start;
                  _fill.color = inside ? onFill : onTrack;
                  canvas.drawCircle(Offset(cx, ty), tickR, _fill);
                }
              }
            }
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

          if (travel > 0.0) {
            _fill.color = nvColor(st.trackRgba);
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(railStart, railY, travel, railThick),
                Radius.circular(railR),
              ),
              _fill,
            );
            if (span.end > span.start) {
              final fLeft = decoded.isRtl ? (railEnd - travel * span.end) : (railStart + travel * span.start);
              final fRight = decoded.isRtl ? (railEnd - travel * span.start) : (railStart + travel * span.end);
              if (fRight > fLeft) {
                _fill.color = nvColor(st.activeRgba);
                canvas.drawRRect(
                  RRect.fromRectAndRadius(
                    Rect.fromLTRB(fLeft, railY, fRight, railY + railThick),
                    Radius.circular(railR),
                  ),
                  _fill,
                );
              }
            }
            if (renderedTicks >= 2) {
              final tickR = math.min(nvSliderTickDiameter * 0.5, railR * 0.85);
              if (tickR >= 0.5) {
                const onFill = Color(0xB4FFFFFF);
                const onTrack = Color(0x78475569);
                for (var i = 0; i < renderedTicks; i++) {
                  final tf = sliderTickFraction(i, renderedTicks);
                  final tx = decoded.isRtl ? (railEnd - travel * tf) : (railStart + travel * tf);
                  final inside = tf >= span.start && tf <= span.end && span.end > span.start;
                  _fill.color = inside ? onFill : onTrack;
                  canvas.drawCircle(Offset(tx, cy), tickR, _fill);
                }
              }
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
  bool isDark = false,
  required Color activeColor,
  required Color trackColor,
  required Paint fillPaint,
}) {
  final w = rect.width;
  final h = rect.height;
  if (w <= 0.0 || h <= 0.0) return;

  final limit = nvSliderFluidStretchLimit;
  final stretchRatio = limit > 0.0 ? (stretchPx / limit) : 0.0;
  final maxCross = vertical ? w : h;
  final thick = math.min(
    fluidTrackThickness(
      nvSliderFluidRestThickness,
      nvSliderFluidExpandedThickness,
      activeT,
      stretchRatio,
    ),
    maxCross,
  );
  if (thick <= 0.0) return;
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

    final renderedTicks = math.min(tickCount, NvSliderPolicy.sliderMaxRenderedTicks);
    if (renderedTicks >= 2) {
      final tickR = math.min(nvSliderTickDiameter * 0.5, radius * 0.6);
      if (tickR >= 0.5) {
        final inset = math.max(radius, tickR + 1.0);
        const onFill = Color(0xCCFFFFFF);
        final onTrack = isDark ? const Color(0xB094A3B8) : const Color(0xB064748B);
        if (vertical) {
          final cx = trackRect.center.dx;
          final usable = math.max(0.0, trackRect.height - inset * 2.0);
          for (var i = 0; i < renderedTicks; i++) {
            final tf = sliderTickFraction(i, renderedTicks);
            final cy = trackRect.bottom - inset - usable * tf;
            final inside = tf >= span.start - 1e-4 && tf <= span.end + 1e-4 && span.end > span.start;
            fillPaint.color = inside ? onFill : onTrack;
            canvas.drawCircle(Offset(cx, cy), tickR, fillPaint);
          }
        } else {
          final cy = trackRect.center.dy;
          final usable = math.max(0.0, trackRect.width - inset * 2.0);
          for (var i = 0; i < renderedTicks; i++) {
            final tf = sliderTickFraction(i, renderedTicks);
            final cx = isRtl ? (trackRect.right - inset - usable * tf) : (trackRect.left + inset + usable * tf);
            final inside = tf >= span.start - 1e-4 && tf <= span.end + 1e-4 && span.end > span.start;
            fillPaint.color = inside ? onFill : onTrack;
            canvas.drawCircle(Offset(cx, cy), tickR, fillPaint);
          }
        }
      }
    }

    if (neutralFraction != null && neutralFraction.isFinite) {
      final nf = neutralFraction.clamp(0.0, 1.0);
      final markerW = math.min(2.0, thick);
      fillPaint.color = isDark ? const Color(0xCCCBD5E1) : const Color(0xB0475569);
      final Rect markerRect;
      if (vertical) {
        final my = trackRect.bottom - trackRect.height * nf;
        markerRect = Rect.fromLTRB(trackRect.left, my - markerW * 0.5, trackRect.right, my + markerW * 0.5);
      } else {
        final mx = isRtl
            ? (trackRect.right - trackRect.width * nf)
            : (trackRect.left + trackRect.width * nf);
        markerRect = Rect.fromLTRB(mx - markerW * 0.5, trackRect.top, mx + markerW * 0.5, trackRect.bottom);
      }
      canvas.drawRect(markerRect, fillPaint);
    }
  } finally {
    canvas.restore();
  }
}
