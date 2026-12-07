/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.slider` ([SliderTable]):
/// mounts a real adaptive Flutter [Slider.adaptive] (with [RotatedBox] `quarterTurns: 3` when
/// vertical), owns box chrome so `NvScenePainter` never paints duplicate background/borders
/// beneath it, honors single-source [NvSliderPolicy], `tint`, `Visual` overrides,
/// `pointerEventsNone`, and ancestor `Interaction.disabled`, preserves `AccessibilityTable` with
/// `Semantics` value & increase/decrease actions, absorbs disabled hits, defers cleanly when
/// visual children exist, and dispatches `SliderTable.eventChange` / `eventCommit` with encoded
/// IEEE-754 `f32` bits in `payload[0]`.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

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
    required this.style,
    required this.pointerEventsNone,
    required this.label,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final bool vertical;
  final NvResolvedSliderStyle style;
  final bool pointerEventsNone;
  final String label;
  final String a11yLabel;
  final String a11yHint;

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
      other.style == style &&
      other.pointerEventsNone == pointerEventsNone &&
      other.label == label &&
      other.a11yLabel == a11yLabel &&
      other.a11yHint == a11yHint;

  @override
  int get hashCode => Object.hash(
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
        style,
        pointerEventsNone,
        label,
        a11yLabel,
        a11yHint,
      );
}

/// Interactive Flutter widget overlay for `nv.slider`, mounted via [NvCanvasView.overlays].
final class NvSliderFlutterOverlay extends NvTableOverlay<NvSliderOverlaySnapshot> {
  const NvSliderFlutterOverlay();

  @override
  Key64 get tableKey => SliderTable.key;

  @override
  bool get ownsBoxChrome => true;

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
    if (sliderHasVisualChildren(tree, index)) {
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
      style: decoded.style,
      pointerEventsNone: decoded.pointerEventsNone,
      label: decoded.label,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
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
    final clampedValue =
        hasRange ? quantizeSliderValue(snapshot.value, bounds.min, bounds.max, snapshot.step) : 0.0;
    final divisions = hasRange ? sliderDivisions(bounds.min, bounds.max, snapshot.step) : null;
    final activeColor = nvColor(st.activeRgba);
    final inactiveColor = nvColor(st.trackRgba);

    void dispatchEvent(int eventId, double raw) {
      final q = quantizeSliderValue(raw, bounds.min, bounds.max, snapshot.step);
      final bits = encodeSliderValueBits(q);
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

    void dispatchStep(double delta) {
      final target = quantizeSliderValue(clampedValue + delta, bounds.min, bounds.max, snapshot.step);
      dispatchEvent(SliderTable.eventChange, target);
      dispatchEvent(SliderTable.eventCommit, target);
    }

    Widget slider = Slider.adaptive(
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
    );

    if (snapshot.vertical) {
      slider = RotatedBox(quarterTurns: 3, child: slider);
    }

    final sliderWidget = Material(
      type: MaterialType.transparency,
      child: Theme(
        data: Theme.of(context).copyWith(
          visualDensity: VisualDensity.standard,
          sliderTheme: SliderTheme.of(context).copyWith(
            trackHeight: NvSliderPolicy.sliderRailThicknessPx.toDouble(),
            overlayShape: SliderComponentShape.noOverlay,
          ),
        ),
        child: _EnsureOverlay(child: Center(child: slider)),
      ),
    );

    // Opaque Listener absorbs margin hits across the full slider rect without competing against
    // Slider's drag recognizer; AbsorbPointer blocks disabled hits from reaching RenderNvCanvas.
    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: Listener(
          behavior: HitTestBehavior.opaque,
          child: sliderWidget,
        ),
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    final stepDelta = hasRange
        ? ((snapshot.step.isFinite && snapshot.step > 0.0)
            ? snapshot.step
            : (bounds.max - bounds.min) / 10.0)
        : 0.0;
    final incValue = hasRange
        ? quantizeSliderValue(clampedValue + stepDelta, bounds.min, bounds.max, snapshot.step)
        : clampedValue;
    final decValue = hasRange
        ? quantizeSliderValue(clampedValue - stepDelta, bounds.min, bounds.max, snapshot.step)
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

/// Ensures Material `Slider` always has an [Overlay] ancestor for its internal [OverlayPortal],
/// even when [NvCanvasView] is embedded directly inside `Directionality` without `MaterialApp`.
final class _EnsureOverlay extends StatefulWidget {
  const _EnsureOverlay({required this.child});

  final Widget child;

  @override
  State<_EnsureOverlay> createState() => _EnsureOverlayState();
}

final class _EnsureOverlayState extends State<_EnsureOverlay> {
  OverlayEntry? _entry;

  @override
  void didUpdateWidget(covariant _EnsureOverlay oldWidget) {
    super.didUpdateWidget(oldWidget);
    _entry?.markNeedsBuild();
  }

  @override
  void dispose() {
    final entry = _entry;
    _entry = null;
    if (entry != null) {
      entry.remove();
      entry.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (Overlay.maybeOf(context) != null) {
      return widget.child;
    }
    _entry ??= OverlayEntry(builder: (_) => widget.child);
    return Overlay(initialEntries: <OverlayEntry>[_entry!]);
  }
}
