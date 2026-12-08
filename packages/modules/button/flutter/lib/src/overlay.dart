/// Pluggable interactive Flutter [NvTableOverlay] leaves for `nv.button` ([ButtonTable]) and
/// `nv.pressable` ([PressableTable]):
/// - [NvButtonFlutterOverlay]: mounts Material [FilledButton] (`Primary`/`Destructive`),
///   [FilledButton.tonal] (`Secondary`), [OutlinedButton] (`Outline`), or [TextButton] (`Ghost`),
///   owns box chrome so `NvScenePainter` never paints duplicate background/borders beneath it,
///   forwards `Visual`/`Typography` overrides via [ButtonStyle], renders [CircularProgressIndicator]
///   when loading, absorbs disabled/loading hits, preserves `nv.accessibility` metadata, and
///   dispatches [RuntimeEvent.press] on tap.
/// - [NvPressableFlutterOverlay]: unstyled interactive pressable overlay preserving arbitrary
///   canvas-painted children while enforcing `Pressable.disabled || loading || Interaction.disabled`,
///   button/loading semantics, hit absorption when disabled, and `RuntimeEvent.press` dispatch.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:nativeview_button_dart/nativeview_button_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.button` node captured by [NvButtonFlutterOverlay].
final class NvButtonOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvButtonOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.label,
    required this.variant,
    required this.size,
    required this.role,
    required this.loading,
    required this.a11yLabel,
    required this.a11yHint,
    required this.style,
  });

  final String label;
  final int variant;
  final int size;
  final int role;
  final bool loading;
  final String a11yLabel;
  final String a11yHint;
  final NvResolvedButtonStyle style;

  @override
  bool operator ==(Object other) =>
      other is NvButtonOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.label == label &&
      other.variant == variant &&
      other.size == size &&
      other.role == role &&
      other.loading == loading &&
      other.a11yLabel == a11yLabel &&
      other.a11yHint == a11yHint &&
      other.style == style;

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
        label,
        variant,
        size,
        role,
        loading,
        a11yLabel,
        a11yHint,
        style,
      );
}

/// Interactive Flutter widget overlay for `nv.button`, mounted via [NvCanvasView.overlays].
final class NvButtonFlutterOverlay extends NvTableOverlay<NvButtonOverlaySnapshot> {
  const NvButtonFlutterOverlay();

  @override
  Key64 get tableKey => ButtonTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    var sz = input.rowBits(ButtonTable.size, fallback: 1);
    if (sz >= NvButtonPolicy.buttonHeightPx.length) sz = 1;
    final minH = NvButtonPolicy.buttonHeightPx[sz].toDouble();
    final padX = NvButtonPolicy.buttonHpadPx[sz].toDouble();
    final padY = NvButtonPolicy.buttonVpadPx[sz].toDouble();
    final fontSize = (input.hasExplicitFontSize && input.fontSize.isFinite && input.fontSize > 0.0)
        ? input.fontSize
        : NvButtonPolicy.buttonFontSizePx[sz].toDouble();
    final fontWeight = (input.hasExplicitFontWeight && input.fontWeight > 0) ? input.fontWeight : 600;
    final expPx = NvLeafMeasureInput.clampNonNeg(input.paddingX);
    final expPy = NvLeafMeasureInput.clampNonNeg(input.paddingY);
    final expBw = NvLeafMeasureInput.clampNonNeg(input.borderWidth);
    final extraPx = math.max(0.0, padX * 2.0 - expPx);
    final extraPy = math.max(0.0, padY * 2.0 - expPy);
    final minCw = math.max(0.0, minH - expPx - expBw * 2.0);
    final minCh = math.max(0.0, minH - expPy - expBw * 2.0);
    var maxTextW = double.infinity;
    if (NvLeafMeasureInput.hasKnown(input.knownWidth)) {
      maxTextW = math.max(0.0, NvLeafMeasureInput.clampNonNeg(input.knownWidth) - extraPx);
    } else if (input.availWidthKind == nvAvailSpaceDefinite) {
      maxTextW = math.max(0.0, NvLeafMeasureInput.clampNonNeg(input.availWidth) - extraPx);
    } else if (input.availWidthKind == nvAvailSpaceMinContent) {
      maxTextW = 0.0;
    }
    final label = input.rowStr(ButtonTable.label);
    var textW = 0.0;
    var textH = fontSize * 1.2;
    if (label.isNotEmpty) {
      final s = textMeasurer(label, fontSize: fontSize, fontWeight: fontWeight, maxWidth: maxTextW);
      textW = s.width;
      textH = s.height;
    }
    if (input.rowBits(ButtonTable.loading) != 0) {
      final s = textMeasurer('...', fontSize: fontSize, fontWeight: fontWeight, maxWidth: maxTextW);
      textW = math.max(textW, s.width);
      textH = math.max(textH, s.height);
    }
    final outW = NvLeafMeasureInput.hasKnown(input.knownWidth)
        ? NvLeafMeasureInput.clampNonNeg(input.knownWidth)
        : math.max(textW + extraPx, minCw);
    final outH = NvLeafMeasureInput.hasKnown(input.knownHeight)
        ? NvLeafMeasureInput.clampNonNeg(input.knownHeight)
        : math.max(textH + extraPy, minCh);
    return Size(outW, outH);
  }

  @override
  NvButtonOverlaySnapshot? capture(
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
    if (buttonHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeButtonNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvButtonOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      label: decoded.label,
      variant: decoded.variant,
      size: decoded.size,
      role: decoded.role,
      loading: decoded.loading,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
      style: decoded.style,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvButtonOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final enabled = snapshot.visible && !st.effectiveDisabled;
    final fillColor = nvColor(st.fillRgba);
    final fgColor = nvColor(st.fgRgba);
    final hasBorder = st.borderWidth > 0.0 && ((st.borderRgba >>> 24) & 0xFF) > 0;
    final borderSide =
        hasBorder ? BorderSide(color: nvColor(st.borderRgba), width: st.borderWidth) : BorderSide.none;
    final maxR = math.min(snapshot.rect.width, snapshot.rect.height) * 0.5;
    final effRadius = maxR > 0.0 ? math.min(st.radius, maxR) : st.radius;
    final hPad = snapshot.rect.width > 0.0
        ? math.min(st.padX, math.max(0.0, snapshot.rect.width * 0.25))
        : st.padX;
    final vPad = snapshot.rect.height > 0.0
        ? math.min(st.padY, math.max(0.0, (snapshot.rect.height - st.fontSize) * 0.25))
        : st.padY;
    final weight = FontWeight.values[((st.fontWeight.clamp(100, 900) + 50) ~/ 100) - 1];
    final labelStyle = snapshot.textStyle.toTextStyle(colorOverride: st.fgRgba).copyWith(
          fontSize: st.fontSize,
          fontWeight: weight,
        );

    final buttonStyle = ButtonStyle(
      backgroundColor: WidgetStatePropertyAll<Color>(fillColor),
      foregroundColor: WidgetStatePropertyAll<Color>(fgColor),
      side: WidgetStatePropertyAll<BorderSide>(borderSide),
      shape: WidgetStatePropertyAll<OutlinedBorder>(
        RoundedRectangleBorder(borderRadius: BorderRadius.circular(effRadius)),
      ),
      padding: WidgetStatePropertyAll<EdgeInsetsGeometry>(
        EdgeInsets.symmetric(horizontal: hPad, vertical: vPad),
      ),
      minimumSize: const WidgetStatePropertyAll<Size>(Size.zero),
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      visualDensity: VisualDensity.standard,
      elevation: const WidgetStatePropertyAll<double>(0.0),
      shadowColor: const WidgetStatePropertyAll<Color>(Colors.transparent),
      textStyle: WidgetStatePropertyAll<TextStyle>(labelStyle),
    );

    final VoidCallback? onPressed = enabled
        ? () {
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
        : null;

    final Widget child;
    if (snapshot.loading) {
      final availW = snapshot.rect.width > 0.0 ? math.max(8.0, snapshot.rect.width - 2.0 * hPad) : 24.0;
      final availH = snapshot.rect.height > 0.0 ? math.max(8.0, snapshot.rect.height - 2.0 * vPad) : 24.0;
      final spinnerSize = math.min(st.fontSize * 1.15, math.min(availW, availH)).clamp(8.0, 24.0);
      child = SizedBox(
        width: spinnerSize,
        height: spinnerSize,
        child: CircularProgressIndicator(
          strokeWidth: 2.0,
          valueColor: AlwaysStoppedAnimation<Color>(fgColor),
        ),
      );
    } else {
      child = Text(
        snapshot.label,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: labelStyle,
      );
    }

    final Widget button = switch (st.variant) {
      NvButtonVariant.secondary => FilledButton.tonal(
          onPressed: onPressed,
          style: buttonStyle,
          child: child,
        ),
      NvButtonVariant.outline => OutlinedButton(
          onPressed: onPressed,
          style: buttonStyle,
          child: child,
        ),
      NvButtonVariant.ghost => TextButton(
          onPressed: onPressed,
          style: buttonStyle,
          child: child,
        ),
      _ => FilledButton(
          onPressed: onPressed,
          style: buttonStyle,
          child: child,
        ),
    };

    // AbsorbPointer keeps disabled/loading button hits from falling through to `RenderNvCanvas`.
    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: button,
      ),
    );
    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.loading && snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    if (semanticLabel != null || semanticHint != null || snapshot.loading) {
      wrapped = Semantics(
        container: true,
        button: true,
        enabled: enabled,
        label: semanticLabel,
        hint: semanticHint,
        value: snapshot.loading ? 'Loading' : null,
        excludeSemantics: snapshot.a11yLabel.isNotEmpty || snapshot.loading,
        child: wrapped,
      );
    }
    if (st.opacity < 1.0) {
      wrapped = Opacity(opacity: st.opacity.clamp(0.0, 1.0), child: wrapped);
    }
    return wrapped;
  }
}

/// Frame-independent snapshot of one live `nv.pressable` node captured by [NvPressableFlutterOverlay].
final class NvPressableOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvPressableOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.role,
    required this.loading,
    required this.pointerEventsNone,
    required this.listensPress,
    required this.a11yRole,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final int role;
  final bool loading;
  final bool pointerEventsNone;
  final bool listensPress;
  final int? a11yRole;
  final String a11yLabel;
  final String a11yHint;

  @override
  bool operator ==(Object other) =>
      other is NvPressableOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.role == role &&
      other.loading == loading &&
      other.pointerEventsNone == pointerEventsNone &&
      other.listensPress == listensPress &&
      other.a11yRole == a11yRole &&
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
        role,
        loading,
        pointerEventsNone,
        listensPress,
        a11yRole,
        a11yLabel,
        a11yHint,
      );
}

/// Interactive Flutter overlay for `nv.pressable` (`PressableTable`): preserves arbitrary
/// canvas-painted children while enforcing `Pressable.disabled || loading || Interaction.disabled`,
/// `Interaction.pointerEvents == None` pass-through, active `Press` listener gating, and
/// deferring non-button ARIA roles (`checkbox`, `switch`, `radio`, `tab`, `menuitem`) to
/// [NvCanvasSemanticsAssembler] so `checked`/`toggled`/`selected` semantics are never shadowed.
final class NvPressableFlutterOverlay extends NvTableOverlay<NvPressableOverlaySnapshot> {
  const NvPressableFlutterOverlay();

  @override
  Key64 get tableKey => PressableTable.key;

  @override
  bool get suppressesTablePainter => false;

  @override
  bool get ownsBoxChrome => false;

  @override
  NvPressableOverlaySnapshot? capture(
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
    final decoded = decodePressableNode(tree, table, row, index, coreDisabledOverride: disabled);
    // Let `NvCanvasSemanticsAssembler` and `RenderNvCanvas` remain the single source of semantics
    // and hit-testing for non-button ARIA triggers (`checkbox`, `switch`, `radio`, `tab`,
    // `menuitem`) unless `loading` needs a dedicated overlay state description.
    if (decoded.a11yRole != null && decoded.a11yRole != NvAriaRole.button && !decoded.loading) {
      return null;
    }
    return NvPressableOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      role: decoded.role,
      loading: decoded.loading,
      pointerEventsNone: decoded.pointerEventsNone,
      listensPress: decoded.listensPress,
      a11yRole: decoded.a11yRole,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvPressableOverlaySnapshot snapshot,
  ) {
    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone && snapshot.listensPress;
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

    Widget wrapped = Semantics(
      container: true,
      button: snapshot.a11yRole == null || snapshot.a11yRole == NvAriaRole.button,
      enabled: enabled,
      label: snapshot.a11yLabel.isNotEmpty ? snapshot.a11yLabel : null,
      hint: snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null,
      value: snapshot.loading ? 'Loading' : null,
      onTap: interactive ? dispatchPress : null,
      child: AbsorbPointer(
        absorbing: !enabled && !snapshot.pointerEventsNone,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: interactive ? dispatchPress : null,
          child: const SizedBox.expand(),
        ),
      ),
    );
    if (snapshot.pointerEventsNone) {
      wrapped = IgnorePointer(ignoring: true, child: wrapped);
    }
    return wrapped;
  }
}
