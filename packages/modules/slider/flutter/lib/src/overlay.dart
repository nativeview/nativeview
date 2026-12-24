/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.slider` ([SliderTable]):
/// mounts a real adaptive Flutter [Slider.adaptive] (with [RotatedBox] `quarterTurns: 3` +
/// forced LTR when vertical, and RTL mirroring when horizontal in RTL), owns box chrome so
/// `NvScenePainter` never paints duplicate background/borders beneath it, honors single-source
/// [NvSliderPolicy], `tint`, `Visual` overrides, `pointerEventsNone`, and ancestor
/// `Interaction.disabled`, preserves `AccessibilityTable` with `Semantics` value &
/// increase/decrease actions, absorbs disabled hits, defers cleanly when visual children exist,
/// and dispatches `SliderTable.eventChange` / `eventCommit` with encoded IEEE-754 `f32` bits in
/// `payload[0]`.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

import 'fluid_widget.dart';
import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.slider` node captured by [NvSliderFlutterOverlay].
final class NvSliderOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvSliderOverlaySnapshot({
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
    required this.vertical,
    required this.isRtl,
    required this.style,
    required this.sliderStyle,
    required this.neutralValue,
    required this.tickCount,
    required this.snapToTicks,
    required this.pointerEventsNone,
    required this.label,
    required this.a11yLabel,
    required this.a11yHint,
    this.colorScheme = NvColorSchemeHint.auto,
    this.hasExplicitTrackBg = false,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final bool vertical;
  final bool isRtl;
  final NvResolvedSliderStyle style;
  final int sliderStyle;
  final double? neutralValue;
  final int tickCount;
  final bool snapToTicks;
  final bool pointerEventsNone;
  final String label;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasExplicitTrackBg;

  bool get isFluid => sliderStyle == NvSliderStyle.fluid;

  @override
  bool operator ==(Object other) =>
      other is NvSliderOverlaySnapshot &&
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
      other.vertical == vertical &&
      other.isRtl == isRtl &&
      other.style == style &&
      other.sliderStyle == sliderStyle &&
      other.neutralValue == neutralValue &&
      other.tickCount == tickCount &&
      other.snapToTicks == snapToTicks &&
      other.pointerEventsNone == pointerEventsNone &&
      other.label == label &&
      other.a11yLabel == a11yLabel &&
      other.a11yHint == a11yHint &&
      other.colorScheme == colorScheme &&
      other.hasExplicitTrackBg == hasExplicitTrackBg;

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
        vertical,
        isRtl,
        style,
        sliderStyle,
        neutralValue,
        tickCount,
        snapToTicks,
        pointerEventsNone,
        label,
        a11yLabel,
        a11yHint,
        colorScheme,
        hasExplicitTrackBg,
      ]);
}

/// Interactive Flutter widget overlay for `nv.slider`, mounted via [NvCanvasView.overlays].
final class NvSliderFlutterOverlay extends NvTableOverlay<NvSliderOverlaySnapshot> {
  const NvSliderFlutterOverlay();

  @override
  Key64 get tableKey => SliderTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  bool ownsNativePointer(NvSliderOverlaySnapshot snapshot) =>
      snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final vertical = input.rowBits(SliderTable.vertical) != 0;
    final insetX = NvLeafMeasureInput.clampNonNeg(input.paddingX) + NvLeafMeasureInput.clampNonNeg(input.borderWidth) * 2.0;
    final insetY = NvLeafMeasureInput.clampNonNeg(input.paddingY) + NvLeafMeasureInput.clampNonNeg(input.borderWidth) * 2.0;
    final thickness = NvSliderPolicy.sliderThicknessPx.toDouble();
    final defLen = NvSliderPolicy.sliderDefaultLengthPx.toDouble();
    final cw = math.max(0.0, (vertical ? thickness : defLen) - insetX);
    final ch = math.max(0.0, (vertical ? defLen : thickness) - insetY);
    final thumbW = math.max(0.0, NvSliderPolicy.sliderThumbDiameterPx.toDouble() - insetX);
    final thumbH = math.max(0.0, NvSliderPolicy.sliderThumbDiameterPx.toDouble() - insetY);
    var iw = cw;
    var ih = ch;
    if (!vertical) {
      if (input.availWidthKind == nvAvailSpaceDefinite) {
        iw = math.min(cw, NvLeafMeasureInput.clampNonNeg(input.availWidth));
      } else if (input.availWidthKind == nvAvailSpaceMinContent) {
        iw = thumbW;
      }
    } else {
      if (input.availHeightKind == nvAvailSpaceDefinite) {
        ih = math.min(ch, NvLeafMeasureInput.clampNonNeg(input.availHeight));
      } else if (input.availHeightKind == nvAvailSpaceMinContent) {
        ih = thumbH;
      }
    }
    return Size(
      NvLeafMeasureInput.hasKnown(input.knownWidth) ? NvLeafMeasureInput.clampNonNeg(input.knownWidth) : iw,
      NvLeafMeasureInput.hasKnown(input.knownHeight) ? NvLeafMeasureInput.clampNonNeg(input.knownHeight) : ih,
    );
  }

  @override
  NvSliderOverlaySnapshot? capture(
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
    if (tree.hasVisualChildren(index)) {
      return null;
    }
    final decoded = decodeSliderNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvSliderOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      value: decoded.value,
      min: decoded.min,
      max: decoded.max,
      step: decoded.step,
      vertical: decoded.vertical,
      isRtl: decoded.isRtl,
      style: decoded.style,
      sliderStyle: decoded.sliderStyle,
      neutralValue: decoded.neutralValue,
      tickCount: decoded.tickCount,
      snapToTicks: decoded.snapToTicks,
      pointerEventsNone: decoded.pointerEventsNone,
      label: decoded.label,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
      colorScheme: decoded.colorScheme,
      hasExplicitTrackBg: decoded.hasExplicitTrackBg,
    );
  }

  static String _formatValue(double v) =>
      v == v.roundToDouble() ? v.round().toString() : v.toStringAsFixed(2);

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvSliderOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final bounds = normalizeSliderBounds(snapshot.min, snapshot.max);
    final hasRange = bounds.max > bounds.min;
    final sliderMin = hasRange ? bounds.min : 0.0;
    final sliderMax = hasRange ? bounds.max : 1.0;
    final clampedValue = hasRange
        ? quantizeSliderTicks(
            snapshot.value,
            bounds.min,
            bounds.max,
            snapshot.step,
            snapshot.tickCount,
            snapshot.snapToTicks,
          )
        : 0.0;
    final divisions = hasRange
        ? (snapshot.snapToTicks && snapshot.tickCount >= 2
            ? math.min(snapshot.tickCount, NvSliderPolicy.sliderMaxRenderedTicks) - 1
            : sliderDivisions(bounds.min, bounds.max, snapshot.step))
        : null;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final isDark = snapshot.colorScheme == NvColorSchemeHint.dark ||
        (snapshot.colorScheme == NvColorSchemeHint.auto && hostDark);
    final activeColor = nvColor(st.activeRgba);
    final inactiveColor = (!snapshot.hasExplicitTrackBg && isDark)
        ? nvColor(nvSliderDarkTrackRgba)
        : nvColor(st.trackRgba);

    void dispatchRawEvent(int eventId, double payloadValue) {
      final bits = encodeSliderValueBits(payloadValue);
      controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.table(
          SliderTable.key,
          eventId,
          nodeId: snapshot.nodeId,
          payload: <int>[bits, 0, 0, 0, 0, 0],
          timestampUs: DateTime.now().microsecondsSinceEpoch,
        ),
      ]);
    }

    void dispatchEvent(int eventId, double raw) {
      final q = quantizeSliderTicks(
        raw,
        bounds.min,
        bounds.max,
        snapshot.step,
        snapshot.tickCount,
        snapshot.snapToTicks,
      );
      dispatchRawEvent(eventId, q);
    }

    void dispatchStep(double delta) {
      final target = quantizeSliderTicks(
        clampedValue + delta,
        bounds.min,
        bounds.max,
        snapshot.step,
        snapshot.tickCount,
        snapshot.snapToTicks,
      );
      dispatchEvent(SliderTable.eventChange, target);
      dispatchEvent(SliderTable.eventCommit, target);
    }

    Widget sliderContent;
    if (snapshot.isFluid) {
      sliderContent = NvFluidSliderWidget(
        value: clampedValue,
        min: bounds.min,
        max: bounds.max,
        step: snapshot.step,
        neutralValue: snapshot.neutralValue,
        tickCount: snapshot.tickCount,
        snapToTicks: snapshot.snapToTicks,
        vertical: snapshot.vertical,
        isRtl: snapshot.isRtl,
        interactive: interactive && hasRange,
        isDark: isDark,
        activeColor: activeColor,
        trackColor: inactiveColor,
        onChanged: (v) => dispatchRawEvent(SliderTable.eventChange, v),
        onCommitted: (v) => dispatchRawEvent(SliderTable.eventCommit, v),
        onStretch: (s) => dispatchRawEvent(SliderTable.eventStretch, s),
      );
    } else {
      final effectiveDir = snapshot.vertical
          ? TextDirection.ltr
          : (snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr);

      Widget slider = Directionality(
        textDirection: effectiveDir,
        child: Slider.adaptive(
          value: clampedValue,
          min: sliderMin,
          max: sliderMax,
          divisions: divisions,
          activeColor: activeColor,
          inactiveColor: inactiveColor,
          thumbColor: activeColor,
          onChanged: (interactive && hasRange)
              ? (v) => dispatchEvent(SliderTable.eventChange, v)
              : null,
          onChangeEnd: (interactive && hasRange)
              ? (v) => dispatchEvent(SliderTable.eventCommit, v)
              : null,
        ),
      );

      if (snapshot.vertical) {
        slider = RotatedBox(quarterTurns: 3, child: slider);
      }

      final Widget centeredSlider = Center(child: slider);
      sliderContent = Material(
        type: MaterialType.transparency,
        child: Theme(
          data: Theme.of(context).copyWith(
            visualDensity: VisualDensity.standard,
            sliderTheme: SliderTheme.of(context).copyWith(
              trackHeight: NvSliderPolicy.sliderRailThicknessPx.toDouble(),
              overlayShape: SliderComponentShape.noOverlay,
              disabledActiveTrackColor: activeColor,
              disabledInactiveTrackColor: inactiveColor,
              disabledThumbColor: activeColor,
            ),
          ),
          // Material Slider uses OverlayPortal internally; fall back to Overlay.wrap when embedded
          // without an ancestor Overlay (e.g. standalone NvCanvasView without MaterialApp).
          child: Overlay.maybeOf(context) != null
              ? centeredSlider
              : Overlay.wrap(child: centeredSlider),
        ),
      );
    }

    // Opaque Listener absorbs margin hits across the full slider rect without competing against
    // Slider's drag recognizer; AbsorbPointer blocks disabled hits from reaching RenderNvCanvas.
    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: Listener(
          behavior: HitTestBehavior.opaque,
          child: sliderContent,
        ),
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    final stepDelta = hasRange
        ? ((snapshot.snapToTicks && snapshot.tickCount >= 2)
            ? (bounds.max - bounds.min) / (snapshot.tickCount - 1)
            : ((snapshot.step.isFinite && snapshot.step > 0.0)
                ? snapshot.step
                : (bounds.max - bounds.min) / 10.0))
        : 0.0;
    final incValue = hasRange
        ? quantizeSliderTicks(
            clampedValue + stepDelta,
            bounds.min,
            bounds.max,
            snapshot.step,
            snapshot.tickCount,
            snapshot.snapToTicks,
          )
        : clampedValue;
    final decValue = hasRange
        ? quantizeSliderTicks(
            clampedValue - stepDelta,
            bounds.min,
            bounds.max,
            snapshot.step,
            snapshot.tickCount,
            snapshot.snapToTicks,
          )
        : clampedValue;

    wrapped = Semantics(
      container: true,
      slider: true,
      enabled: enabled,
      label: semanticLabel,
      hint: semanticHint,
      value: _formatValue(clampedValue),
      increasedValue: hasRange ? _formatValue(incValue) : null,
      decreasedValue: hasRange ? _formatValue(decValue) : null,
      onIncrease: (interactive && hasRange) ? () => dispatchStep(stepDelta) : null,
      onDecrease: (interactive && hasRange) ? () => dispatchStep(-stepDelta) : null,
      excludeSemantics: true,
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
