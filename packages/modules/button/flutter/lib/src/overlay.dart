/// Pluggable interactive Flutter [NvTableOverlay] for `nv.button` ([ButtonTable]): mounts
/// Material [FilledButton] (`Primary`/`Destructive`), [FilledButton.tonal] (`Secondary`),
/// [OutlinedButton] (`Outline`), or [TextButton] (`Ghost`), forwards `Visual`/`Typography`
/// overrides via [ButtonStyle], renders [CircularProgressIndicator] when loading, and dispatches
/// [RuntimeEvent.press] on tap.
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
    required this.style,
  });

  final String label;
  final int variant;
  final int size;
  final int role;
  final bool loading;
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
        style,
      );
}

/// Interactive Flutter widget overlay for `nv.button`, mounted via [NvCanvasView.overlays].
final class NvButtonFlutterOverlay extends NvTableOverlay<NvButtonOverlaySnapshot> {
  const NvButtonFlutterOverlay();

  @override
  Key64 get tableKey => ButtonTable.key;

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
        EdgeInsets.symmetric(horizontal: st.padX, vertical: vPad),
      ),
      minimumSize: const WidgetStatePropertyAll<Size>(Size.zero),
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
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
      final spinnerSize = (st.fontSize * 1.15).clamp(12.0, 24.0);
      final spinner = SizedBox(
        width: spinnerSize,
        height: spinnerSize,
        child: CircularProgressIndicator(
          strokeWidth: 2.0,
          valueColor: AlwaysStoppedAnimation<Color>(fgColor),
        ),
      );
      child = snapshot.label.isNotEmpty
          ? Semantics(label: snapshot.label, child: spinner)
          : spinner;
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

    Widget wrapped = SizedBox.expand(child: button);
    if (st.opacity < 1.0) {
      wrapped = Opacity(opacity: st.opacity.clamp(0.0, 1.0), child: wrapped);
    }
    return wrapped;
  }
}
