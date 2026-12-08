/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.date_picker` ([DatePickerTable]):
/// mounts a native trigger displaying `YYYY-MM-DD` (or placeholder) + calendar icon that invokes
/// Flutter's [showDatePicker] using UTC [DateTime]s and normalized `[min, max]` bounds, emits
/// `DatePickerTable.eventChange` carrying packed `YYYYMMDD` in `payload[0]`, owns box chrome,
/// honors RTL [Directionality], `pointerEventsNone`, non-compounding disabled dimming, and defers
/// cleanly when visual children exist.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_date_picker_dart/nativeview_date_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.date_picker` node captured by
/// [NvDatePickerFlutterOverlay].
final class NvDatePickerOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvDatePickerOverlaySnapshot({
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

  final int value;
  final int min;
  final int max;
  final String placeholder;
  final String label;
  final bool isRtl;
  final NvResolvedDatePickerStyle style;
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
      other is NvDatePickerOverlaySnapshot &&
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
        value,
        min,
        max,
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

/// Interactive Flutter widget overlay for `nv.date_picker`, mounted via [NvCanvasView.overlays].
final class NvDatePickerFlutterOverlay extends NvTableOverlay<NvDatePickerOverlaySnapshot> {
  const NvDatePickerFlutterOverlay();

  @override
  Key64 get tableKey => DatePickerTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final sz = input.measureClampedBox(
      NvDatePickerPolicy.datePickerDefaultWidthPx.toDouble(),
      NvDatePickerPolicy.datePickerDefaultHeightPx.toDouble(),
      minWidth: NvDatePickerPolicy.datePickerMinWidthPx.toDouble(),
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvDatePickerOverlaySnapshot? capture(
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
    if (datePickerHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeDatePickerNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvDatePickerOverlaySnapshot(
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
    NvDatePickerOverlaySnapshot snapshot,
  ) {
    return _NvDatePickerTrigger(
      controller: controller,
      snapshot: snapshot,
    );
  }
}

final class _NvDatePickerTrigger extends StatefulWidget {
  const _NvDatePickerTrigger({
    required this.controller,
    required this.snapshot,
  });

  final NvCanvasController controller;
  final NvDatePickerOverlaySnapshot snapshot;

  @override
  State<_NvDatePickerTrigger> createState() => _NvDatePickerTriggerState();
}

final class _NvDatePickerTriggerState extends State<_NvDatePickerTrigger> {
  bool _dialogOpen = false;

  static FontWeight _fontWeight(int w) {
    if (w >= 800) return FontWeight.w800;
    if (w >= 700) return FontWeight.w700;
    if (w >= 600) return FontWeight.w600;
    if (w >= 500) return FontWeight.w500;
    if (w <= 300) return FontWeight.w300;
    return FontWeight.w400;
  }

  Future<void> _openPicker() async {
    if (_dialogOpen) return;
    if (Navigator.maybeOf(context) == null ||
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) == null) {
      return;
    }
    final snap = widget.snapshot;
    final bounds = normalizeDateBounds(snap.min, snap.max);
    final firstDate =
        bounds.min != nvDateNone ? dateToUtcDateTime(bounds.min)! : DateTime.utc(1, 1, 1);
    final lastDate =
        bounds.max != nvDateNone ? dateToUtcDateTime(bounds.max)! : DateTime.utc(9999, 12, 31);

    final int initPacked;
    if (unpackDate(snap.value) != null) {
      initPacked = clampDate(snap.value, snap.min, snap.max);
    } else {
      final now = DateTime.now().toUtc();
      final today = packDate(now.year, now.month, now.day) ?? 20260101;
      initPacked = clampDate(today, snap.min, snap.max);
    }
    final initialDate = dateToUtcDateTime(initPacked) ?? firstDate;

    _dialogOpen = true;
    final DateTime? picked;
    try {
      picked = await showDatePicker(
        context: context,
        initialDate: initialDate,
        firstDate: firstDate,
        lastDate: lastDate,
        textDirection: snap.isRtl ? TextDirection.rtl : TextDirection.ltr,
      );
    } finally {
      _dialogOpen = false;
    }
    if (!mounted || picked == null || widget.controller.isDisposed) return;
    final latest = widget.snapshot;
    if (!latest.visible || latest.disabled || latest.pointerEventsNone) return;
    final raw = dateFromDateTime(picked);
    if (raw == null) return;
    final clamped = clampDate(raw, latest.min, latest.max);
    if (clamped == nvDateNone) return;
    widget.controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.table(
        DatePickerTable.key,
        DatePickerTable.eventChange,
        nodeId: latest.nodeId,
        payload: <int>[encodeDatePayload(clamped), 0, 0, 0, 0, 0],
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  @override
  Widget build(BuildContext context) {
    final snapshot = widget.snapshot;
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final useHostDarkDefaults = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;
    final bgRgba =
        (!st.hasExplicitBg && useHostDarkDefaults) ? nvDatePickerDarkBgRgba : st.bgRgba;
    final borderRgba = (!st.hasExplicitBorder && !snapshot.hasTint && useHostDarkDefaults)
        ? nvDatePickerDarkBorderRgba
        : st.borderRgba;
    final textRgba = (!snapshot.hasExplicitTextColor && useHostDarkDefaults)
        ? nvDatePickerDarkTextRgba
        : st.textRgba;
    final placeholderRgba =
        useHostDarkDefaults ? nvDatePickerDarkPlaceholderRgba : st.placeholderRgba;
    final iconRgba = snapshot.hasTint ? st.tintRgba : textRgba;

    final enabled = snapshot.visible && !snapshot.disabled;
    final canOpenDialog = Navigator.maybeOf(context) != null &&
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) != null;
    final interactive = enabled && !snapshot.pointerEventsNone && canOpenDialog;
    final iso = formatIsoDate(snapshot.value);
    final displayText = iso ?? snapshot.placeholder;
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;
    final fontWeight = _fontWeight(snapshot.fontWeight);
    final rawFamily = snapshot.textStyle.fontFamily;
    final fontFamily = (rawFamily != null && rawFamily.isNotEmpty) ? rawFamily : null;

    final trigger = Directionality(
      textDirection: textDir,
      child: Material(
        color: nvColor(bgRgba),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(st.radius),
          side: BorderSide(
            color: nvColor(borderRgba),
            width: st.borderWidth,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: interactive ? _openPicker : null,
          child: Padding(
            padding: EdgeInsets.symmetric(horizontal: nvDatePickerPaddingX),
            child: Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    displayText,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: snapshot.fontSize,
                      fontWeight: fontWeight,
                      fontFamily: fontFamily,
                      color: nvColor(iso != null ? textRgba : placeholderRgba),
                    ),
                  ),
                ),
                const SizedBox(width: 6.0),
                Icon(
                  Icons.calendar_today,
                  size: nvDatePickerIconSize,
                  color: nvColor(iconRgba),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: !enabled,
        child: trigger,
      ),
    );

    final semanticLabel = snapshot.a11yLabel.isNotEmpty
        ? snapshot.a11yLabel
        : (snapshot.label.isNotEmpty ? snapshot.label : null);
    final semanticHint = snapshot.a11yHint.isNotEmpty ? snapshot.a11yHint : null;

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
