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
        placeholder,
        label,
        isRtl,
        style,
        fontSize,
        fontWeight,
        pointerEventsNone,
        a11yLabel,
        a11yHint,
      );
}

/// Interactive Flutter widget overlay for `nv.date_picker`, mounted via [NvCanvasView.overlays].
final class NvDatePickerFlutterOverlay extends NvTableOverlay<NvDatePickerOverlaySnapshot> {
  const NvDatePickerFlutterOverlay();

  @override
  Key64 get tableKey => DatePickerTable.key;

  @override
  bool get ownsBoxChrome => true;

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
    );
  }

  static Future<void> _openPicker(
    BuildContext context,
    NvCanvasController controller,
    NvDatePickerOverlaySnapshot snapshot,
  ) async {
    final bounds = normalizeDateBounds(snapshot.min, snapshot.max);
    final firstDate =
        bounds.min != nvDateNone ? dateToUtcDateTime(bounds.min)! : DateTime.utc(1, 1, 1);
    final lastDate =
        bounds.max != nvDateNone ? dateToUtcDateTime(bounds.max)! : DateTime.utc(9999, 12, 31);

    final int initPacked;
    if (unpackDate(snapshot.value) != null) {
      initPacked = clampDate(snapshot.value, snapshot.min, snapshot.max);
    } else {
      final now = DateTime.now().toUtc();
      final today = packDate(now.year, now.month, now.day) ?? 20260101;
      initPacked = clampDate(today, snapshot.min, snapshot.max);
    }
    final initialDate = dateToUtcDateTime(initPacked) ?? firstDate;

    final picked = await showDatePicker(
      context: context,
      initialDate: initialDate,
      firstDate: firstDate,
      lastDate: lastDate,
      textDirection: snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr,
    );
    if (picked == null || controller.isDisposed) return;
    final raw = dateFromDateTime(picked);
    if (raw == null) return;
    final clamped = clampDate(raw, snapshot.min, snapshot.max);
    if (clamped == nvDateNone) return;
    controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.table(
        DatePickerTable.key,
        DatePickerTable.eventChange,
        nodeId: snapshot.nodeId,
        payload: <int>[encodeDatePayload(clamped), 0, 0, 0, 0, 0],
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvDatePickerOverlaySnapshot snapshot,
  ) {
    final st = snapshot.style;
    final enabled = snapshot.visible && !snapshot.disabled;
    final interactive = enabled && !snapshot.pointerEventsNone;
    final iso = formatIsoDate(snapshot.value);
    final displayText = iso ?? snapshot.placeholder;
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;

    final trigger = Directionality(
      textDirection: textDir,
      child: Material(
        color: nvColor(st.bgRgba),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(st.radius),
          side: BorderSide(
            color: nvColor(st.borderRgba),
            width: st.borderWidth,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: interactive ? () => _openPicker(context, controller, snapshot) : null,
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
                      color: nvColor(iso != null ? st.textRgba : st.placeholderRgba),
                    ),
                  ),
                ),
                const SizedBox(width: 6.0),
                Icon(
                  Icons.calendar_today,
                  size: nvDatePickerIconSize,
                  color: nvColor(st.iconRgba),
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
