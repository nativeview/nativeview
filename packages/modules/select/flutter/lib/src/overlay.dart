/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.select` ([SelectTable]): mounts
/// a real Material [DropdownButton] wrapped in [Directionality] and [Material], honors `disabled`
/// options, controlled `SelectTable.eventChange` dispatch without local state mutation,
/// `ownsBoxChrome`, `pointerEventsNone`, non-compounding disabled dimming, and defers cleanly when
/// visual children exist.
library;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_select_dart/nativeview_select_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.select` node captured by [NvSelectFlutterOverlay].
final class NvSelectOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvSelectOverlaySnapshot({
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
    required this.placeholder,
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
    this.hasExplicitTextColor = false,
  });

  final List<NvSelectOption> options;
  final int selectedIndex;
  final String placeholder;
  final String label;
  final bool isRtl;
  final NvResolvedSelectStyle style;
  final double fontSize;
  final int fontWeight;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final bool hasExplicitTextColor;

  @override
  bool operator ==(Object other) =>
      other is NvSelectOverlaySnapshot &&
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
      other.placeholder == placeholder &&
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
        placeholder,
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
        hasExplicitTextColor,
      ]);
}

/// Interactive Flutter widget overlay for `nv.select`, mounted via [NvCanvasView.overlays].
final class NvSelectFlutterOverlay extends NvTableOverlay<NvSelectOverlaySnapshot> {
  const NvSelectFlutterOverlay();

  @override
  Key64 get tableKey => SelectTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    // The trigger fits the widest of its option labels (`sizing_labels`).
    final fontSize = input.hasExplicitFontSize && input.fontSize.isFinite && input.fontSize > 0.0
        ? input.fontSize
        : nvSelectFontSize;
    final fontWeight = input.hasExplicitFontWeight && input.fontWeight > 0 ? input.fontWeight : 400;
    final labels =
        nvLeafMeasureLines(textMeasurer, input.rowStr(SelectTable.sizingLabels), fontSize: fontSize, fontWeight: fontWeight);
    // The placeholder only shows (and so only sizes the trigger) without a valid selection.
    final selected = input.rowBits(SelectTable.selectedIndex, fallback: 0xFFFFFFFF).toSigned(32);
    final placeholder = selected >= 0 && selected < labels.count
        ? const NvLeafLineWidths()
        : nvLeafMeasureLines(textMeasurer, input.rowStr(SelectTable.placeholder), fontSize: fontSize, fontWeight: fontWeight);
    final textW = labels.maxWidth > placeholder.maxWidth ? labels.maxWidth : placeholder.maxWidth;
    final textH = labels.maxHeight > placeholder.maxHeight ? labels.maxHeight : placeholder.maxHeight;
    final paddingX = NvLeafMeasureInput.clampNonNeg(input.paddingX);
    final borderWidth = NvLeafMeasureInput.clampNonNeg(input.borderWidth);
    final insetY = NvLeafMeasureInput.clampNonNeg(input.paddingY) + borderWidth * 2.0;
    final sz = input.measureClampedBox(
      nvSelectPreferredTriggerWidth(textW, paddingX: paddingX, borderWidth: borderWidth),
      textH + insetY > nvSelectDefaultHeight ? textH + insetY : nvSelectDefaultHeight,
      minWidth: nvSelectMinWidth,
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvSelectOverlaySnapshot? capture(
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
    if (selectHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeSelectNode(
      tree,
      table,
      row,
      index,
      resources: resources,
      coreDisabledOverride: disabled,
    );
    return NvSelectOverlaySnapshot(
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
      placeholder: decoded.placeholder,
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
    NvSelectOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final isDark = snapshot.colorScheme == NvColorSchemeHint.dark ||
        (snapshot.colorScheme == NvColorSchemeHint.auto && hostDark);
    final useHostDarkDefaults = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;
    final bgRgba =
        (!st.hasExplicitBg && useHostDarkDefaults) ? nvSelectDarkBgRgba : st.bgRgba;
    final borderRgba = (!st.hasExplicitBorder && !snapshot.hasTint && useHostDarkDefaults)
        ? nvSelectDarkBorderRgba
        : st.borderRgba;
    final textRgba = (!snapshot.hasExplicitTextColor && useHostDarkDefaults)
        ? nvSelectDarkTextRgba
        : st.textRgba;
    final placeholderRgba =
        useHostDarkDefaults ? nvSelectDarkPlaceholderRgba : st.placeholderRgba;
    final chevronRgba = snapshot.hasTint ? st.tintRgba : textRgba;
    final Color? dropdownColor;
    if (st.hasExplicitBg) {
      dropdownColor = nvColor(
        resolveSelectPopupBgRgba(st.bgRgba, dark: isDark, resolvedTextRgba: textRgba),
      );
    } else if (snapshot.colorScheme != NvColorSchemeHint.auto) {
      dropdownColor = nvColor(bgRgba);
    } else {
      dropdownColor = null;
    }

    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final hasNavigator = Navigator.maybeOf(context) != null;
    final hasMaterialLocalizations =
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) != null;
    final hasSelection =
        snapshot.selectedIndex >= 0 && snapshot.selectedIndex < snapshot.options.length;
    final currentVal = hasSelection ? snapshot.selectedIndex : null;
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;
    final fontWeight = _fontWeight(snapshot.fontWeight);
    final rawFamily = snapshot.textStyle.fontFamily;
    final fontFamily = (rawFamily != null && rawFamily.isNotEmpty) ? rawFamily : null;

    final items = <DropdownMenuItem<int>>[
      for (var i = 0; i < snapshot.options.length; i++)
        DropdownMenuItem<int>(
          value: i,
          enabled: !snapshot.options[i].disabled,
          child: Text(
            snapshot.options[i].label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: snapshot.fontSize,
              fontWeight: fontWeight,
              fontFamily: fontFamily,
              color: snapshot.options[i].disabled
                  ? nvColor(textRgba).withValues(alpha: nvSelectDisabledOpacity)
                  : nvColor(textRgba),
            ),
          ),
        ),
    ];

    final hintWidget = Text(
      snapshot.placeholder,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: TextStyle(
        fontSize: snapshot.fontSize,
        fontWeight: fontWeight,
        fontFamily: fontFamily,
        color: nvColor(placeholderRgba),
      ),
    );
    final selectedTextWidget = hasSelection
        ? Text(
            snapshot.options[snapshot.selectedIndex].label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              fontSize: snapshot.fontSize,
              fontWeight: fontWeight,
              fontFamily: fontFamily,
              color: nvColor(textRgba),
            ),
          )
        : hintWidget;

    final Widget triggerChild = hasMaterialLocalizations
        ? DropdownButtonHideUnderline(
            child: DropdownButton<int>(
              value: currentVal,
              hint: hintWidget,
              disabledHint: selectedTextWidget,
              isExpanded: true,
              isDense: true,
              dropdownColor: dropdownColor,
              iconEnabledColor: nvColor(chevronRgba),
              iconDisabledColor: nvColor(chevronRgba),
              iconSize: nvSelectChevronSize + 4.0,
              items: items,
              onChanged: (interactive && hasNavigator && snapshot.options.isNotEmpty)
                  ? (int? idx) {
                      if (idx == null ||
                          idx < 0 ||
                          idx >= snapshot.options.length ||
                          snapshot.options[idx].disabled) {
                        return;
                      }
                      controller.dispatch(<RuntimeEvent>[
                        RuntimeEvent.table(
                          SelectTable.key,
                          SelectTable.eventChange,
                          nodeId: snapshot.nodeId,
                          payload: <int>[encodeSelectIndex(idx), 0, 0, 0, 0, 0],
                          timestampUs: DateTime.now().microsecondsSinceEpoch,
                        ),
                      ]);
                    }
                  : null,
            ),
          )
        : Row(
            children: <Widget>[
              Expanded(child: selectedTextWidget),
              Icon(
                Icons.arrow_drop_down,
                size: nvSelectChevronSize + 4.0,
                color: nvColor(chevronRgba),
              ),
            ],
          );

    final dropdown = Directionality(
      textDirection: textDir,
      child: Container(
        decoration: BoxDecoration(
          color: nvColor(bgRgba),
          borderRadius: BorderRadius.circular(st.radius),
          border: Border.all(
            color: nvColor(borderRgba),
            width: st.borderWidth,
          ),
        ),
        padding: EdgeInsets.symmetric(horizontal: nvSelectPaddingX),
        alignment: AlignmentDirectional.centerStart,
        child: triggerChild,
      ),
    );

    final materialDropdown = Material(
      type: MaterialType.transparency,
      child: dropdown,
    );

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: materialDropdown,
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;
    final displayText =
        hasSelection ? snapshot.options[snapshot.selectedIndex].label : snapshot.placeholder;

    wrapped = Semantics(
      container: true,
      button: true,
      enabled: enabled,
      label: semanticLabel,
      hint: semanticHint,
      value: displayText,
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
