/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.stepper` ([StepperTable]):
/// mounts a clipped horizontal split `−` / `+` pill (`Material(clipBehavior: Clip.hardEdge)`),
/// per-half boundary disabled state without double-dimming, light/dark + `tint`, RTL support,
/// `measureLeaf` + `ownsNativePointer`, dispatching `StepperTable.eventChange` +
/// `StepperTable.eventCommit`, and deferring cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.stepper` node captured by [NvStepperFlutterOverlay].
final class NvStepperOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvStepperOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.value,
    required this.min,
    required this.max,
    required this.step,
    required this.wraps,
    required this.label,
    required this.isRtl,
    required this.style,
    required this.pointerEventsNone,
    required this.a11yLabel,
    required this.a11yHint,
    this.colorScheme = NvColorSchemeHint.auto,
    this.hasTint = false,
    this.hasExplicitTextColor = false,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final bool wraps;
  final String label;
  final bool isRtl;
  final NvResolvedStepperStyle style;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final bool hasExplicitTextColor;

  @override
  bool operator ==(Object other) =>
      other is NvStepperOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.value == value &&
      other.min == min &&
      other.max == max &&
      other.step == step &&
      other.wraps == wraps &&
      other.label == label &&
      other.isRtl == isRtl &&
      other.style == style &&
      other.pointerEventsNone == pointerEventsNone &&
      other.a11yLabel == a11yLabel &&
      other.a11yHint == a11yHint &&
      other.colorScheme == colorScheme &&
      other.hasTint == hasTint &&
      other.hasExplicitTextColor == hasExplicitTextColor;

  @override
  int get hashCode => Object.hashAll(<Object?>[
        nodeId,
        rect,
        textStyle,
        visible,
        disabled,
        zOrder,
        clipRect,
        transform,
        value,
        min,
        max,
        step,
        wraps,
        label,
        isRtl,
        style,
        pointerEventsNone,
        a11yLabel,
        a11yHint,
        colorScheme,
        hasTint,
        hasExplicitTextColor,
      ]);
}

/// Interactive Flutter widget overlay for `nv.stepper`, mounted via [NvCanvasView.overlays].
final class NvStepperFlutterOverlay extends NvTableOverlay<NvStepperOverlaySnapshot> {
  const NvStepperFlutterOverlay();

  @override
  Key64 get tableKey => StepperTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  bool ownsNativePointer(NvStepperOverlaySnapshot snapshot) {
    final b = normalizeStepperBounds(snapshot.min, snapshot.max);
    return snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone && b.max > b.min;
  }

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    final sz = measureStepperLeaf(input);
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvStepperOverlaySnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) {
    if (stepperHasVisualChildren(tree, index)) return null;
    final decoded = decodeStepperNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvStepperOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      value: decoded.row.value,
      min: decoded.row.min,
      max: decoded.row.max,
      step: decoded.row.step,
      wraps: decoded.row.wraps,
      label: decoded.row.label,
      isRtl: decoded.isRtl,
      style: decoded.style,
      pointerEventsNone: decoded.pointerEventsNone,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
      colorScheme: decoded.colorScheme,
      hasTint: decoded.hasTint,
      hasExplicitTextColor: decoded.hasExplicitTextColor,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvStepperOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final useHostDark = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;

    final surfaceRgba = (!st.hasExplicitBg && useHostDark)
        ? nvStepperSurfaceRgba(dark: true)
        : st.surfaceRgba;
    final borderRgba = (!st.hasExplicitBorder && useHostDark)
        ? nvStepperBorderRgba(dark: true)
        : st.borderRgba;
    final dividerRgba = (!st.hasExplicitBorder && useHostDark)
        ? nvStepperDividerRgba(dark: true)
        : st.dividerRgba;
    final glyphRgba = (!snapshot.hasTint && !snapshot.hasExplicitTextColor && useHostDark)
        ? nvStepperGlyphRgba(dark: true)
        : st.glyphRgba;
    final accentRgba = (!snapshot.hasTint && useHostDark)
        ? nvStepperAccentRgba(dark: true)
        : st.accentRgba;

    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final canDec = canDecrementStepper(
      snapshot.value,
      snapshot.min,
      snapshot.max,
      wraps: snapshot.wraps,
      disabled: !enabled,
    );
    final canInc = canIncrementStepper(
      snapshot.value,
      snapshot.min,
      snapshot.max,
      wraps: snapshot.wraps,
      disabled: !enabled,
    );

    final baseGlyph = nvColor(glyphRgba);
    Color glyphFor(bool halfEnabled) {
      if (!halfEnabled && !snapshot.disabled) {
        return baseGlyph.withValues(alpha: baseGlyph.a * nvStepperBoundaryDisabledAlpha);
      }
      return baseGlyph;
    }

    void dispatchStep(int delta) {
      if (!interactive || controller.isDisposed) return;
      final next = stepStepperValue(
        snapshot.value,
        snapshot.min,
        snapshot.max,
        snapshot.step,
        wraps: snapshot.wraps,
        deltaSteps: delta,
      );
      if (next == null) return;
      final bits = encodeStepperValue(next);
      final ts = DateTime.now().microsecondsSinceEpoch;
      controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.table(
          StepperTable.key,
          StepperTable.eventChange,
          nodeId: snapshot.nodeId,
          payload: <int>[bits, 0, 0, 0, 0, 0],
          timestampUs: ts,
        ),
        RuntimeEvent.table(
          StepperTable.key,
          StepperTable.eventCommit,
          nodeId: snapshot.nodeId,
          payload: <int>[bits, 0, 0, 0, 0, 0],
          timestampUs: ts,
        ),
      ]);
    }

    final splashColor = nvColor(accentRgba).withValues(alpha: 0.16);
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;
    final maxSplash = math.max(16.0, math.min(snapshot.rect.width * 0.35, snapshot.rect.height * 0.7));

    Widget halfButton({
      required bool isPlus,
      required bool halfEnabled,
      required String semanticLabel,
      required VoidCallback onTap,
    }) {
      return Expanded(
        child: Semantics(
          button: true,
          enabled: halfEnabled,
          label: semanticLabel,
          child: InkResponse(
            containedInkWell: true,
            highlightShape: BoxShape.rectangle,
            radius: maxSplash,
            splashColor: splashColor,
            highlightColor: splashColor,
            onTap: (interactive && halfEnabled) ? onTap : null,
            child: SizedBox.expand(
              child: CustomPaint(
                painter: _StepperGlyphPainter(isPlus: isPlus, color: glyphFor(halfEnabled)),
              ),
            ),
          ),
        ),
      );
    }

    final pill = Directionality(
      textDirection: textDir,
      child: Material(
        color: nvColor(surfaceRgba),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(st.radius),
          side: BorderSide(color: nvColor(borderRgba), width: st.borderWidth),
        ),
        clipBehavior: Clip.hardEdge,
        child: Row(
          children: <Widget>[
            halfButton(
              isPlus: false,
              halfEnabled: canDec,
              semanticLabel: 'Decrement',
              onTap: () => dispatchStep(-1),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 6.0),
              child: SizedBox(
                width: st.borderWidth,
                height: double.infinity,
                child: ColoredBox(color: nvColor(dividerRgba)),
              ),
            ),
            halfButton(
              isPlus: true,
              halfEnabled: canInc,
              semanticLabel: 'Increment',
              onTap: () => dispatchStep(1),
            ),
          ],
        ),
      ),
    );

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(absorbing: !enabled, child: pill),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;

    wrapped = Semantics(
      container: true,
      enabled: enabled,
      label: semanticLabel,
      hint: semanticHint,
      child: wrapped,
    );

    if (snapshot.pointerEventsNone) {
      wrapped = IgnorePointer(ignoring: true, child: wrapped);
    }

    final effOpacity = st.opacity.clamp(0.0, 1.0);
    if (effOpacity < 1.0) {
      wrapped = Opacity(opacity: effOpacity, child: wrapped);
    }
    return wrapped;
  }
}

final class _StepperGlyphPainter extends CustomPainter {
  const _StepperGlyphPainter({required this.isPlus, required this.color});

  final bool isPlus;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0.0 || size.height <= 0.0) return;
    final arm = math.min(size.height * 0.18, size.width * 0.22).clamp(3.0, 7.0);
    final strokeW = (size.height * 0.055).clamp(1.5, 2.25);
    final cx = size.width * 0.5;
    final cy = size.height * 0.5;
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = strokeW
      ..strokeCap = StrokeCap.round
      ..isAntiAlias = true
      ..color = color;
    canvas.drawLine(Offset(cx - arm, cy), Offset(cx + arm, cy), paint);
    if (isPlus) {
      canvas.drawLine(Offset(cx, cy - arm), Offset(cx, cy + arm), paint);
    }
  }

  @override
  bool shouldRepaint(_StepperGlyphPainter oldDelegate) =>
      oldDelegate.isPlus != isPlus || oldDelegate.color != color;
}
