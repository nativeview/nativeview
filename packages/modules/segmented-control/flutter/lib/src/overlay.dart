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

  /// The mounted control's natural sizes, shared by every overlay instance.
  static final NvNativeLeafProbe _probe = NvNativeLeafProbe(defaultHeight: nvSegmentedControlDefaultHeight);

  /// Sizes the control to the real [SegmentedButton] it mounts, laid out offscreen with every
  /// segment label (`sizing_labels`), so segments never truncate and the leaf keeps the button's
  /// own height. Without a natural size it falls back to the shared content measure (equal segments
  /// fitting the widest label) at the last natural height.
  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final fontSize = input.fontSize.isFinite && input.fontSize > 0.0 ? input.fontSize : 13.0;
    final fontWeight = input.fontWeight > 0 ? input.fontWeight : 500;
    final labels = input.rowStr(SegmentedControlTable.sizingLabels);
    final labelList = labels.isEmpty ? const <String>[] : labels.split('\n');
    final count = math.min(labelList.length, nvMaxSegments);
    final selected = input.rowBits(SegmentedControlTable.selectedIndex, fallback: 0xFFFFFFFF).toSigned(32);
    final borderWidth = input.borderWidth.isFinite && input.borderWidth > 0.0 ? input.borderWidth : 1.0;
    final sz = _probe.measure(
      input,
      key: (labels, selected, fontSize, fontWeight, borderWidth),
      build: () => _probeControl(labelList.sublist(0, count), selected, fontSize, fontWeight, borderWidth),
      minWidth: (naturalWidth) => math.min(naturalWidth, _segmentWidths(count, 0.0).min),
      fallback: (minHeight) => _measureContent(input, textMeasurer, fontSize, fontWeight, minHeight),
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  /// Preferred and minimum border-box widths of [count] equal segments the widest [widestLabel]
  /// wide (`0`: one minimum segment).
  static ({double preferred, double min}) _segmentWidths(int count, double widestLabel) {
    final minSegW = nvSegmentedControlMinSegmentWidth;
    final inset = nvSegmentedControlInnerInset;
    final n = count > 0 ? count : 1;
    final labelSegW = widestLabel + nvSegmentedControlSegmentPaddingX * 2.0;
    final segW = count == 0 || labelSegW < minSegW ? minSegW : labelSegW;
    return (preferred: n * segW + inset * 2.0, min: n * minSegW + inset * 2.0);
  }

  /// Shared content measure: equal segments fitting the widest label, [minHeight] tall.
  static NvLeafMeasureSize? _measureContent(
      NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer, double fontSize, int fontWeight, double minHeight) {
    final labels = nvLeafMeasureLines(textMeasurer, input.rowStr(SegmentedControlTable.sizingLabels),
        fontSize: fontSize, fontWeight: fontWeight);
    final widths = _segmentWidths(labels.count, labels.maxWidth);
    final height = math.max(minHeight, labels.maxHeight + nvSegmentedControlInnerInset * 2.0);
    return input.measureClampedBox(widths.preferred, height, minWidth: widths.min);
  }

  /// The control [buildOverlay] mounts, shrink-wrapped to its labels, for [measureLeaf].
  static Widget _probeControl(List<String> labels, int selected, double fontSize, int fontWeight, double borderWidth) {
    if (labels.isEmpty) return const SizedBox.shrink();
    const color = Color(0xFF000000);
    return Material(
      type: MaterialType.transparency,
      child: SegmentedButton<int>(
        segments: <ButtonSegment<int>>[
          for (var i = 0; i < labels.length; i++)
            _segment(i, labels[i], fontSize, fontWeight, null, selected: i == selected, enabled: true),
        ],
        selected: selected >= 0 && selected < labels.length ? <int>{selected} : const <int>{},
        emptySelectionAllowed: true,
        showSelectedIcon: false,
        style: _buttonStyle(
          background: (_) => color,
          foreground: (_) => color,
          border: color,
          borderWidth: borderWidth,
          radius: nvSegmentedControlOuterRadius,
        ),
      ),
    );
  }

  /// One segment showing [label] (bolder while [selected]).
  static ButtonSegment<int> _segment(int value, String label, double fontSize, int fontWeight, String? family,
          {required bool selected, required bool enabled}) =>
      ButtonSegment<int>(
        value: value,
        enabled: enabled,
        label: Text(
          label,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: TextStyle(
            fontSize: fontSize,
            fontWeight: nvFontWeight(selected ? math.max(fontWeight, 600) : fontWeight),
            fontFamily: family,
          ),
        ),
      );

  /// The compact, shrink-wrapped segment style the control mounts with.
  static ButtonStyle _buttonStyle({
    required Color? Function(Set<WidgetState>) background,
    required Color? Function(Set<WidgetState>) foreground,
    required Color border,
    required double borderWidth,
    required double radius,
  }) =>
      ButtonStyle(
        backgroundColor: WidgetStateProperty.resolveWith<Color?>(background),
        foregroundColor: WidgetStateProperty.resolveWith<Color?>(foreground),
        side: WidgetStatePropertyAll<BorderSide>(BorderSide(color: border, width: borderWidth)),
        shape: WidgetStatePropertyAll<OutlinedBorder>(
          RoundedRectangleBorder(borderRadius: BorderRadius.circular(radius)),
        ),
        padding: WidgetStatePropertyAll<EdgeInsetsGeometry>(
          EdgeInsets.symmetric(horizontal: math.min(nvSegmentedControlSegmentPaddingX, 8.0)),
        ),
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        visualDensity: VisualDensity.compact,
        minimumSize: const WidgetStatePropertyAll<Size>(Size.zero),
      );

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
    if (tree.hasVisualChildren(index)) {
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
          _segment(i, snapshot.options[i].label, snapshot.fontSize, snapshot.fontWeight, fontFamily,
              selected: i == snapshot.selectedIndex, enabled: enabled && !snapshot.options[i].disabled),
      ];
      final selectedSet = hasSelection ? <int>{snapshot.selectedIndex} : const <int>{};
      final buttonStyle = _buttonStyle(
        background: (states) => states.contains(WidgetState.selected) ? nvColor(pillRgba) : nvColor(trackRgba),
        foreground: (states) {
          final base = states.contains(WidgetState.selected)
              ? nvColor(selectedTextRgba)
              : nvColor(textRgba);
          if (states.contains(WidgetState.disabled) && !snapshot.disabled) {
            return base.withValues(alpha: base.a * nvSegmentedControlDisabledOpacity);
          }
          return base;
        },
        border: nvColor(borderRgba),
        borderWidth: st.borderWidth,
        radius: st.outerRadius,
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
