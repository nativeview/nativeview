/// Shared `nv.slider` scene-row readers used by [NvSliderFlutterOverlay] and
/// [NvSliderTablePainter] so visual-child deferral, ancestor `Interaction.disabled` /
/// `pointerEvents` inheritance, accessibility metadata, and `Visual` override resolution stay
/// identical across live widget overlays and headless canvas painting.
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

/// Decoded `nv.slider` row merged with inherited `Interaction`, `Visual`, and `Accessibility`.
final class NvSliderDecodedNode {
  const NvSliderDecodedNode({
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
}

/// Reads `nv.slider` together with node-own `nv.visual`, `nv.accessibility`, and ancestor
/// `nv.interaction.disabled` / `pointerEvents`.
NvSliderDecodedNode decodeSliderNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final value = table.f32(row, SliderTable.value);
  final min = table.f32(row, SliderTable.min);
  final max = table.f32(row, SliderTable.max);
  final step = table.f32(row, SliderTable.step);
  final disabled = table.boolean(row, SliderTable.disabled);
  final vertical = table.boolean(row, SliderTable.vertical);
  final label = s.str(table, row, SliderTable.label);
  final tintRgba = table.optColor(row, SliderTable.tint)?.packed;
  final sliderStyle = table.enumValue(row, SliderTable.style);
  final neutralValue = table.optF32(row, SliderTable.neutralValue);
  final tickCount = table.u32(row, SliderTable.tickCount) & 0xFFFF;
  final snapToTicks = table.boolean(row, SliderTable.snapToTicks);
  final coreDisabled = coreDisabledOverride ?? tree.isSubtreeDisabled(index);
  final pointerEventsNone = tree.isPointerEventsNone(index);
  final isRtl = s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;

  var visBg = 0;
  double? explicitOpacity;
  final v = tree.visual;
  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp.clamp(0.0, 1.0) < 1.0) {
      explicitOpacity = rawOp;
    }
  }

  final colorScheme = tree.inheritedColorScheme(index);
  final hasExplicitTrackBg = ((visBg >>> 24) & 0xFF) > 0;
  final style = resolveSliderStyle(
    disabled: disabled,
    coreDisabled: coreDisabled,
    tintRgba: tintRgba,
    visBackgroundRgba: visBg,
    explicitOpacity: explicitOpacity,
    dark: colorScheme == NvColorSchemeHint.dark,
  );
  final a11y = tree.accessibilityText(index);
  return NvSliderDecodedNode(
    value: value,
    min: min,
    max: max,
    step: step,
    vertical: vertical,
    isRtl: isRtl,
    style: style,
    sliderStyle: sliderStyle,
    neutralValue: neutralValue,
    tickCount: tickCount,
    snapToTicks: snapToTicks,
    pointerEventsNone: pointerEventsNone,
    label: label,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
    colorScheme: colorScheme,
    hasExplicitTrackBg: hasExplicitTrackBg,
  );
}
