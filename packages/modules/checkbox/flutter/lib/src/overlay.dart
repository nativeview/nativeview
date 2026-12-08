/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.checkbox` ([CheckboxTable]):
/// mounts a real Flutter [Checkbox] (`tristate: true`), owns box chrome so `NvScenePainter` never
/// paints duplicate background/borders beneath it, honors single-source [NvCheckboxPolicy], `tint`,
/// `Visual` overrides, `pointerEventsNone`, and ancestor `Interaction.disabled`, preserves
/// `AccessibilityTable.label`/`hint` with `onTap` on [Semantics], absorbs disabled hits, defers
/// cleanly when visual children exist, and dispatches [RuntimeEvent.press] on toggle.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.checkbox` node captured by [NvCheckboxFlutterOverlay].
final class NvCheckboxOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvCheckboxOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.style,
    required this.pointerEventsNone,
    required this.label,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final NvResolvedCheckboxStyle style;
  final bool pointerEventsNone;
  final String label;
  final String a11yLabel;
  final String a11yHint;

  @override
  bool operator ==(Object other) =>
      other is NvCheckboxOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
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
        style,
        pointerEventsNone,
        label,
        a11yLabel,
        a11yHint,
      );
}

/// Interactive Flutter widget overlay for `nv.checkbox`, mounted via [NvCanvasView.overlays].
final class NvCheckboxFlutterOverlay extends NvTableOverlay<NvCheckboxOverlaySnapshot> {
  const NvCheckboxFlutterOverlay();

  @override
  Key64 get tableKey => CheckboxTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final side = NvCheckboxPolicy.checkboxBoxSizePx.toDouble();
    final sz = input.measureFixedBox(side, side);
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvCheckboxOverlaySnapshot? capture(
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
    if (checkboxHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeCheckboxNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvCheckboxOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      style: decoded.style,
      pointerEventsNone: decoded.pointerEventsNone,
      label: decoded.label,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvCheckboxOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final triValue = checkboxStateToTriBool(st.state);
    final accentColor = nvColor(st.accentRgba);
    final uncheckedFillColor = nvColor(st.uncheckedFillRgba);
    final borderColor = nvColor(st.borderRgba);
    final checkColor = nvColor(st.checkRgba);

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

    final ValueChanged<bool?>? onChanged = interactive ? (_) => dispatchPress() : null;

    final checkboxWidget = Material(
      type: MaterialType.transparency,
      clipBehavior: Clip.hardEdge,
      child: Theme(
        data: Theme.of(context).copyWith(visualDensity: VisualDensity.standard),
        child: Center(
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: SizedBox(
              width: Checkbox.width,
              height: Checkbox.width,
              child: OverflowBox(
                maxWidth: 48.0,
                maxHeight: 48.0,
                child: Checkbox(
                  tristate: true,
                  value: triValue,
                  onChanged: onChanged,
                  materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                  visualDensity: VisualDensity.standard,
                  splashRadius: Checkbox.width * 0.5,
                  checkColor: checkColor,
                  fillColor: WidgetStateProperty.resolveWith<Color>(
                    (states) => st.isActive ? accentColor : uncheckedFillColor,
                  ),
                  side: BorderSide(color: borderColor, width: st.borderWidth),
                  shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(st.radius)),
                ),
              ),
            ),
          ),
        ),
      ),
    );

    // Opaque GestureDetector absorbs margin taps across the full checkbox rect without double-firing
    // when Checkbox wins the gesture arena; AbsorbPointer blocks disabled hits from RenderNvCanvas.
    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: interactive ? dispatchPress : null,
          child: checkboxWidget,
        ),
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    wrapped = Semantics(
      container: true,
      checked: st.isChecked,
      mixed: st.isIndeterminate,
      enabled: enabled,
      label: semanticLabel,
      hint: semanticHint,
      onTap: interactive ? dispatchPress : null,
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
