/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.segmented_control`
/// ([SegmentedControlTable]): mounts a real Material [SegmentedButton] with
/// `emptySelectionAllowed: true`, `multiSelectionEnabled: false`, disabled segment
/// handling, dark/light `color_scheme` styling, `tint`, `pointerEventsNone`, and
/// visual-child deferral.
library;

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.segmented_control` node.
final class NvSegmentedControlOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvSegmentedControlOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.options,
    required this.selectedIndex,
    required this.label,
    required this.isRtl,
    required this.style,
    required this.fontSize,
    required this.fontWeight,
    required this.pointerEventsNone,
    required this.a11yLabel,
    required this.a11yHint,
    this.colorScheme = NvColorSchemeHint.auto,
    this.hasTint = false,
    this.tintRgba,
    this.hasExplicitTextColor = false,
  });

  final List<NvSegmentOption> options;
  final int selectedIndex;
  final String label;
  final bool isRtl;
  final NvResolvedSegmentedControlStyle style;
  final double fontSize;
  final int fontWeight;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final int? tintRgba;
  final bool hasExplicitTextColor;

  @override
  bool operator ==(Object other) =>
      other is NvSegmentedControlOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      listEquals(other.options, options) &&
      other.selectedIndex == selectedIndex &&
      other.label == label &&
      other.isRtl == isRtl &&
      other.style == style &&
      other.fontSize == fontSize &&
      other.fontWeight == fontWeight &&
      other.pointerEventsNone == pointerEventsNone &&
      other.a11yLabel == a11yLabel &&
      other.a11yHint == a11yHint &&
      other.colorScheme == colorScheme &&
      other.hasTint == hasTint &&
      other.tintRgba == tintRgba &&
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
        Object.hashAll(options),
        selectedIndex,
        label,
        isRtl,
        style,
        fontSize,
        fontWeight,
        pointerEventsNone,
        a11yLabel,
        a11yHint,
        colorScheme,
        hasTint,
        tintRgba,
        hasExplicitTextColor,
      ]);
}

/// Interactive Flutter widget overlay for `nv.segmented_control`.
final class NvSegmentedControlFlutterOverlay
    extends NvTableOverlay<NvSegmentedControlOverlaySnapshot> {
  const NvSegmentedControlFlutterOverlay();

  @override
  Key64 get tableKey => SegmentedControlTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  bool ownsNativePointer(NvSegmentedControlOverlaySnapshot snapshot) =>
      snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    // Equal segments fitting the widest `sizing_labels` line (every segment label).
    final fontSize = input.fontSize.isFinite && input.fontSize > 0.0 ? input.fontSize : 13.0;
    final fontWeight = input.fontWeight > 0 ? input.fontWeight : 500;
    final labels = nvLeafMeasureLines(textMeasurer, input.rowStr(SegmentedControlTable.sizingLabels),
        fontSize: fontSize, fontWeight: fontWeight);
    final minSegW = NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx.toDouble();
    final padX = NvSegmentedControlPolicy.segmentedControlSegmentPaddingXPx.toDouble();
    final inset = NvSegmentedControlPolicy.segmentedControlInnerInsetPx.toDouble();
    final count = labels.count > 0 ? labels.count : 1;
    final labelSegW = labels.maxWidth + padX * 2.0;
    final segW = labels.count == 0 || labelSegW < minSegW ? minSegW : labelSegW;
    final sz = input.measureClampedBox(
      count * segW + inset * 2.0,
      NvSegmentedControlPolicy.segmentedControlDefaultHeightPx.toDouble(),
      minWidth: count * minSegW + inset * 2.0,
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvSegmentedControlOverlaySnapshot? capture(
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
    if (segmentedControlHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeSegmentedControlNode(
      tree,
      table,
      row,
      index,
      resources: resources,
      coreDisabledOverride: disabled,
    );
    return NvSegmentedControlOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      options: decoded.options,
      selectedIndex: decoded.selectedIndex,
      label: decoded.label,
      isRtl: decoded.isRtl,
      style: decoded.style,
      fontSize: decoded.fontSize,
      fontWeight: decoded.fontWeight,
      pointerEventsNone: decoded.pointerEventsNone,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
      colorScheme: decoded.colorScheme,
      hasTint: decoded.hasTint,
      tintRgba: decoded.tintRgba,
      hasExplicitTextColor: decoded.hasExplicitTextColor,
    );
  }

  static FontWeight _fontWeight(int w) {
    if (w >= 800) return FontWeight.w800;
    if (w >= 700) return FontWeight.w700;
    if (w >= 600) return FontWeight.w600;
    if (w >= 500) return FontWeight.w500;
    if (w <= 300) return FontWeight.w300;
    return FontWeight.w400;
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvSegmentedControlOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final useHostDark = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;

    final trackRgba = (!st.hasExplicitBg && useHostDark)
        ? nvSegmentedControlTrackRgba(dark: true)
        : st.trackRgba;
    final pillRgba = (!snapshot.hasTint && useHostDark)
        ? nvSegmentedControlPillRgba(dark: true)
        : st.pillRgba;
    final borderRgba = (!st.hasExplicitBorder && useHostDark)
        ? nvSegmentedControlBorderRgba(dark: true)
        : st.borderRgba;
    final textRgba = (!snapshot.hasExplicitTextColor && useHostDark)
        ? nvSegmentedControlTextRgba(dark: true)
        : st.textRgba;
    final selectedTextRgba = snapshot.hasTint && snapshot.tintRgba != null
        ? contrastingSegmentTextRgba(snapshot.tintRgba!, underRgba: trackRgba)
        : textRgba;

    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final count = math.min(snapshot.options.length, nvMaxSegments);
    final hasSelection = snapshot.selectedIndex >= 0 && snapshot.selectedIndex < count;
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;
    final fontWeight = _fontWeight(snapshot.fontWeight);
    final rawFamily = snapshot.textStyle.fontFamily;
    final fontFamily = (rawFamily != null && rawFamily.isNotEmpty) ? rawFamily : null;

    final Widget control;
    if (count == 0) {
      control = Container(
        decoration: BoxDecoration(
          color: nvColor(trackRgba),
          borderRadius: BorderRadius.circular(st.outerRadius),
          border: Border.all(color: nvColor(borderRgba), width: st.borderWidth),
        ),
      );
    } else {
      final segments = <ButtonSegment<int>>[
        for (var i = 0; i < count; i++)
          ButtonSegment<int>(
            value: i,
            enabled: enabled && !snapshot.options[i].disabled,
            label: Text(
              snapshot.options[i].label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: snapshot.fontSize,
                fontWeight: i == snapshot.selectedIndex
                    ? _fontWeight(math.max(snapshot.fontWeight, 600))
                    : fontWeight,
                fontFamily: fontFamily,
              ),
            ),
          ),
      ];
      final selectedSet = hasSelection ? <int>{snapshot.selectedIndex} : const <int>{};
      final buttonStyle = ButtonStyle(
        backgroundColor: WidgetStateProperty.resolveWith<Color?>((states) {
          if (states.contains(WidgetState.selected)) return nvColor(pillRgba);
          return nvColor(trackRgba);
        }),
        foregroundColor: WidgetStateProperty.resolveWith<Color?>((states) {
          final base = states.contains(WidgetState.selected)
              ? nvColor(selectedTextRgba)
              : nvColor(textRgba);
          if (states.contains(WidgetState.disabled) && !snapshot.disabled) {
            return base.withValues(alpha: base.a * nvSegmentedControlDisabledOpacity);
          }
          return base;
        }),
        side: WidgetStatePropertyAll<BorderSide>(
          BorderSide(color: nvColor(borderRgba), width: st.borderWidth),
        ),
        shape: WidgetStatePropertyAll<OutlinedBorder>(
          RoundedRectangleBorder(borderRadius: BorderRadius.circular(st.outerRadius)),
        ),
        padding: WidgetStatePropertyAll<EdgeInsetsGeometry>(
          EdgeInsets.symmetric(horizontal: math.min(nvSegmentedControlSegmentPaddingX, 8.0)),
        ),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        visualDensity: VisualDensity.compact,
        minimumSize: const WidgetStatePropertyAll<Size>(Size.zero),
      );

      control = SegmentedButton<int>(
        segments: segments,
        selected: selectedSet,
        emptySelectionAllowed: true,
        multiSelectionEnabled: false,
        showSelectedIcon: false,
        style: buttonStyle,
        onSelectionChanged: enabled
            ? (Set<int> next) {
                if (!interactive) return;
                if (next.isEmpty) return;
                final idx = next.first;
                if (idx < 0 || idx >= count || snapshot.options[idx].disabled) return;
                if (idx == snapshot.selectedIndex) return;
                controller.dispatch(<RuntimeEvent>[
                  RuntimeEvent.table(
                    SegmentedControlTable.key,
                    SegmentedControlTable.eventChange,
                    nodeId: snapshot.nodeId,
                    payload: <int>[encodeSegmentIndex(idx), 0, 0, 0, 0, 0],
                    timestampUs: DateTime.now().microsecondsSinceEpoch,
                  ),
                ]);
              }
            : null,
      );
    }

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: Material(
          type: MaterialType.transparency,
          child: Directionality(
            textDirection: textDir,
            child: control,
          ),
        ),
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    final selectedText = hasSelection ? snapshot.options[snapshot.selectedIndex].label : '';

    wrapped = Semantics(
      container: true,
      enabled: enabled,
      label: semanticLabel,
      hint: semanticHint,
      value: selectedText,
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
