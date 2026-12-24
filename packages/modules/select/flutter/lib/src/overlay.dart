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

  /// The mounted trigger's natural sizes, shared by every overlay instance.
  static final NvNativeLeafProbe _probe = NvNativeLeafProbe(defaultHeight: nvSelectDefaultHeight);

  @override
  Key64 get tableKey => SelectTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  /// Sizes the trigger to the real [DropdownButton] it mounts, laid out offscreen with every option
  /// label (`sizing_labels`) and the placeholder while unselected, so the leaf gets the dropdown's
  /// own dense height and the width of its widest label. Without a natural size it falls back to
  /// the shared content measure at the last natural height.
  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final fontSize = _fontSizeOf(input);
    final fontWeight = _fontWeightOf(input);
    final labels = input.rowStr(SelectTable.sizingLabels);
    final labelList = labels.isEmpty ? const <String>[] : labels.split('\n');
    // The placeholder only shows (and so only sizes the trigger) without a valid selection.
    final selected = input.rowBits(SelectTable.selectedIndex, fallback: 0xFFFFFFFF).toSigned(32);
    final placeholder = selected >= 0 && selected < labelList.length ? '' : input.rowStr(SelectTable.placeholder);
    final borderWidth = input.borderWidth.isFinite && input.borderWidth > 0.0 ? input.borderWidth : 1.0;
    final sz = _probe.measure(
      input,
      key: (labels, placeholder, fontSize, fontWeight, borderWidth),
      build: () => _probeTrigger(labelList, placeholder, fontSize, fontWeight, borderWidth),
      minWidth: (_) => nvSelectMinWidth,
      fallback: (minHeight) => _measureContent(input, textMeasurer, fontSize, fontWeight, minHeight),
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  static double _fontSizeOf(NvLeafMeasureInput input) =>
      input.hasExplicitFontSize && input.fontSize.isFinite && input.fontSize > 0.0 ? input.fontSize : nvSelectFontSize;

  static int _fontWeightOf(NvLeafMeasureInput input) =>
      input.hasExplicitFontWeight && input.fontWeight > 0 ? input.fontWeight : 400;

  /// The trigger [buildOverlay] mounts, shrink-wrapped to its widest label, for [measureLeaf].
  static Widget _probeTrigger(
      List<String> labels, String placeholder, double fontSize, int fontWeight, double borderWidth) {
    const color = Color(0xFF000000);
    final weight = nvFontWeight(fontWeight);
    return Localizations(
      locale: const Locale('en'),
      delegates: const <LocalizationsDelegate<dynamic>>[
        DefaultMaterialLocalizations.delegate,
        DefaultWidgetsLocalizations.delegate,
      ],
      child: Material(
        type: MaterialType.transparency,
        child: _triggerBox(
          bg: color,
          border: color,
          radius: 0.0,
          borderWidth: borderWidth,
          child: DropdownButtonHideUnderline(
            child: _dropdown(
              value: null,
              expanded: false,
              items: <DropdownMenuItem<int>>[
                for (var i = 0; i < labels.length; i++)
                  DropdownMenuItem<int>(value: i, child: _label(labels[i], fontSize, weight, null, color)),
              ],
              hint: placeholder.isEmpty ? null : _label(placeholder, fontSize, weight, null, color),
              disabledHint: null,
              dropdownColor: null,
              iconColor: color,
              onChanged: null,
            ),
          ),
        ),
      ),
    );
  }

  /// Shared content measure: the widest label at [fontSize] / [fontWeight], at least [minHeight].
  static NvLeafMeasureSize? _measureContent(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer,
      double fontSize, int fontWeight, double minHeight) {
    final labels =
        nvLeafMeasureLines(textMeasurer, input.rowStr(SelectTable.sizingLabels), fontSize: fontSize, fontWeight: fontWeight);
    final selected = input.rowBits(SelectTable.selectedIndex, fallback: 0xFFFFFFFF).toSigned(32);
    final placeholder = selected >= 0 && selected < labels.count
        ? const NvLeafLineWidths()
        : nvLeafMeasureLines(textMeasurer, input.rowStr(SelectTable.placeholder), fontSize: fontSize, fontWeight: fontWeight);
    final textW = labels.maxWidth > placeholder.maxWidth ? labels.maxWidth : placeholder.maxWidth;
    final textH = labels.maxHeight > placeholder.maxHeight ? labels.maxHeight : placeholder.maxHeight;
    final paddingX = NvLeafMeasureInput.clampNonNeg(input.paddingX);
    final borderWidth = NvLeafMeasureInput.clampNonNeg(input.borderWidth);
    final insetY = NvLeafMeasureInput.clampNonNeg(input.paddingY) + borderWidth * 2.0;
    return input.measureClampedBox(
      nvSelectPreferredTriggerWidth(textW, paddingX: paddingX, borderWidth: borderWidth),
      textH + insetY > minHeight ? textH + insetY : minHeight,
      minWidth: nvSelectMinWidth,
    );
  }

  /// One label line as the trigger and its menu show it.
  static Text _label(String text, double fontSize, FontWeight weight, String? family, Color color) => Text(
        text,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: TextStyle(fontSize: fontSize, fontWeight: weight, fontFamily: family, color: color),
      );

  /// The trigger's bordered box (policy horizontal padding) around [child].
  static Widget _triggerBox({
    required Color bg,
    required Color border,
    required double radius,
    required double borderWidth,
    required Widget child,
  }) =>
      Container(
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(radius),
          border: Border.all(color: border, width: borderWidth),
        ),
        padding: EdgeInsets.symmetric(horizontal: nvSelectPaddingX),
        alignment: AlignmentDirectional.centerStart,
        child: child,
      );

  /// The dense Material dropdown the trigger mounts.
  static DropdownButton<int> _dropdown({
    required int? value,
    required bool expanded,
    required List<DropdownMenuItem<int>> items,
    required Widget? hint,
    required Widget? disabledHint,
    required Color? dropdownColor,
    required Color iconColor,
    required ValueChanged<int?>? onChanged,
  }) =>
      DropdownButton<int>(
        value: value,
        hint: hint,
        disabledHint: disabledHint,
        isExpanded: expanded,
        isDense: true,
        dropdownColor: dropdownColor,
        iconEnabledColor: iconColor,
        iconDisabledColor: iconColor,
        iconSize: nvSelectChevronSize + 4.0,
        items: items,
        onChanged: onChanged,
      );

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
    if (tree.hasVisualChildren(index)) {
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
    final fontWeight = nvFontWeight(snapshot.fontWeight);
    final rawFamily = snapshot.textStyle.fontFamily;
    final fontFamily = (rawFamily != null && rawFamily.isNotEmpty) ? rawFamily : null;

    final items = <DropdownMenuItem<int>>[
      for (var i = 0; i < snapshot.options.length; i++)
        DropdownMenuItem<int>(
          value: i,
          enabled: !snapshot.options[i].disabled,
          child: _label(
            snapshot.options[i].label,
            snapshot.fontSize,
            fontWeight,
            fontFamily,
            snapshot.options[i].disabled
                ? nvColor(textRgba).withValues(alpha: nvSelectDisabledOpacity)
                : nvColor(textRgba),
          ),
        ),
    ];

    final hintWidget = _label(snapshot.placeholder, snapshot.fontSize, fontWeight, fontFamily, nvColor(placeholderRgba));
    final selectedTextWidget = hasSelection
        ? _label(snapshot.options[snapshot.selectedIndex].label, snapshot.fontSize, fontWeight, fontFamily,
            nvColor(textRgba))
        : hintWidget;

    final Widget triggerChild = hasMaterialLocalizations
        ? DropdownButtonHideUnderline(
            child: _dropdown(
              value: currentVal,
              expanded: true,
              items: items,
              hint: hintWidget,
              disabledHint: selectedTextWidget,
              dropdownColor: dropdownColor,
              iconColor: nvColor(chevronRgba),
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
      child: _triggerBox(
        bg: nvColor(bgRgba),
        border: nvColor(borderRgba),
        radius: st.radius,
        borderWidth: st.borderWidth,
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
