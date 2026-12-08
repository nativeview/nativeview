/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.toggle` ([ToggleTable]): mounts a
/// real adaptive Flutter [Switch.adaptive], owns box chrome so `NvScenePainter` never paints
/// duplicate background/borders beneath it, honors `tint` and `Visual` overrides, wraps disabled
/// overlays in [AbsorbPointer], preserves `AccessibilityTable.label`/`hint` via [Semantics],
/// defers cleanly when visual children exist, and dispatches [RuntimeEvent.press] on toggle.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_toggle_dart/nativeview_toggle_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.toggle` node captured by [NvToggleFlutterOverlay].
final class NvToggleOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvToggleOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.checked,
    required this.pointerEventsNone,
    required this.label,
    required this.tintRgba,
    required this.visBgRgba,
    required this.hasExplicitOpacity,
    required this.opacity,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final bool checked;
  final bool pointerEventsNone;
  final String label;
  final int? tintRgba;
  final int visBgRgba;
  final bool hasExplicitOpacity;
  final double opacity;
  final String a11yLabel;
  final String a11yHint;

  @override
  bool operator ==(Object other) =>
      other is NvToggleOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.checked == checked &&
      other.pointerEventsNone == pointerEventsNone &&
      other.label == label &&
      other.tintRgba == tintRgba &&
      other.visBgRgba == visBgRgba &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.opacity == opacity &&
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
        checked,
        pointerEventsNone,
        label,
        tintRgba,
        visBgRgba,
        hasExplicitOpacity,
        opacity,
        a11yLabel,
        a11yHint,
      );
}

/// Interactive Flutter widget overlay for `nv.toggle`, mounted via [NvCanvasView.overlays].
final class NvToggleFlutterOverlay extends NvTableOverlay<NvToggleOverlaySnapshot> {
  const NvToggleFlutterOverlay();

  static const Color _defaultInactiveTrack = Color.fromARGB(96, 142, 142, 147);

  @override
  Key64 get tableKey => ToggleTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final sz = input.measureFixedBox(44.0, 24.0);
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvToggleOverlaySnapshot? capture(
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
    if (toggleHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeToggleNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvToggleOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      checked: decoded.checked,
      pointerEventsNone: decoded.pointerEventsNone,
      label: decoded.label,
      tintRgba: decoded.tintRgba,
      visBgRgba: decoded.visBgRgba,
      hasExplicitOpacity: decoded.hasExplicitOpacity,
      opacity: decoded.opacity,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvToggleOverlaySnapshot snapshot,
  ) {
    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final activeTrackColor = nvColor(snapshot.tintRgba ?? nvToggleDefaultCheckedTint);
    final inactiveTrackColor = ((snapshot.visBgRgba >>> 24) & 0xFF) > 0
        ? nvColor(snapshot.visBgRgba)
        : _defaultInactiveTrack;

    void dispatchPress() {
      final center = snapshot.rect.center;
      controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.press(
          snapshot.nodeId,
          center.dx,
          center.dy,
          timestampUs: DateTime.now().microsecondsSinceEpoch,
        ),
      ]);
    }

    final ValueChanged<bool>? onChanged = interactive ? (_) => dispatchPress() : null;

    final switchWidget = Material(
      type: MaterialType.transparency,
      child: Theme(
        data: Theme.of(context).copyWith(visualDensity: VisualDensity.standard),
        child: Center(
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: Switch.adaptive(
              value: snapshot.checked,
              activeTrackColor: activeTrackColor,
              activeThumbColor: Colors.white,
              inactiveTrackColor: inactiveTrackColor,
              inactiveThumbColor: Colors.white,
              materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
              onChanged: onChanged,
            ),
          ),
        ),
      ),
    );

    // Opaque GestureDetector absorbs margin taps across the full toggle rect (without double-firing
    // when Switch wins the gesture arena); AbsorbPointer blocks disabled taps from reaching RenderNvCanvas.
    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: interactive ? dispatchPress : null,
          child: switchWidget,
        ),
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    if (semanticLabel != null || semanticHint != null) {
      wrapped = Semantics(
        container: true,
        toggled: snapshot.checked,
        enabled: enabled,
        label: semanticLabel,
        hint: semanticHint,
        onTap: onChanged != null ? () => onChanged(!snapshot.checked) : null,
        excludeSemantics: true,
        child: wrapped,
      );
    }

    if (snapshot.pointerEventsNone) {
      wrapped = IgnorePointer(ignoring: true, child: wrapped);
    }

    final effOpacity = snapshot.hasExplicitOpacity
        ? snapshot.opacity.clamp(0.0, 1.0)
        : (snapshot.disabled ? nvToggleDisabledOpacity : 1.0);
    if (effOpacity < 1.0) {
      wrapped = Opacity(opacity: effOpacity, child: wrapped);
    }
    return wrapped;
  }
}
