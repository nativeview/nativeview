/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.time_picker` ([TimePickerTable]):
/// mounts a trigger displaying formatted 12h/24h time (or placeholder) + crisp vector clock glyph
/// that opens Flutter's [showTimePicker] with `MediaQuery(alwaysUse24HourFormat: use24h)` and
/// light/dark [Theme], clamps to `[min, max]`, dispatches `TimePickerTable.eventChange`, implements
/// `measureLeaf` + `ownsNativePointer`, and defers cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_time_picker_dart/nativeview_time_picker_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.time_picker` node captured by
/// [NvTimePickerFlutterOverlay].
final class NvTimePickerOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvTimePickerOverlaySnapshot({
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
    required this.stepSeconds,
    required this.use24h,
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
  final int stepSeconds;
  final bool use24h;
  final String placeholder;
  final String label;
  final bool isRtl;
  final NvResolvedTimePickerStyle style;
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
      other is NvTimePickerOverlaySnapshot &&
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
      other.stepSeconds == stepSeconds &&
      other.use24h == use24h &&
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
        stepSeconds,
        use24h,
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

/// Interactive Flutter widget overlay for `nv.time_picker`, mounted via [NvCanvasView.overlays].
final class NvTimePickerFlutterOverlay extends NvTableOverlay<NvTimePickerOverlaySnapshot> {
  const NvTimePickerFlutterOverlay();

  @override
  Key64 get tableKey => TimePickerTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  bool ownsNativePointer(NvTimePickerOverlaySnapshot snapshot) =>
      snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    final sz = measureTimePickerLeaf(input);
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvTimePickerOverlaySnapshot? capture(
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
    if (timePickerHasVisualChildren(tree, index)) return null;
    final decoded = decodeTimePickerNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvTimePickerOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      value: decoded.row.value,
      min: decoded.row.min,
      max: decoded.row.max,
      stepSeconds: decoded.row.stepSeconds,
      use24h: decoded.row.use24h,
      placeholder: decoded.row.placeholder,
      label: decoded.row.label,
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
    NvTimePickerOverlaySnapshot snapshot,
  ) {
    return _NvTimePickerTrigger(controller: controller, snapshot: snapshot);
  }
}

final class _ClockGlyphPainter extends CustomPainter {
  const _ClockGlyphPainter(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final sz = math.min(size.width, size.height);
    if (sz < 4.0) return;
    final cx = size.width * 0.5;
    final cy = size.height * 0.5;
    final radius = math.max(sz * 0.5, 2.0);
    final strokeW = (sz * 0.095).clamp(1.0, 2.0);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = strokeW
      ..strokeCap = StrokeCap.round
      ..isAntiAlias = true
      ..color = color;
    canvas.drawCircle(Offset(cx, cy), math.max(1.0, radius - strokeW * 0.5), paint);
    canvas.drawLine(Offset(cx, cy), Offset(cx, cy - radius * 0.52), paint);
    canvas.drawLine(Offset(cx, cy), Offset(cx + radius * 0.36, cy), paint);
  }

  @override
  bool shouldRepaint(_ClockGlyphPainter oldDelegate) => oldDelegate.color != color;
}

final class _NvTimePickerTrigger extends StatefulWidget {
  const _NvTimePickerTrigger({required this.controller, required this.snapshot});

  final NvCanvasController controller;
  final NvTimePickerOverlaySnapshot snapshot;

  @override
  State<_NvTimePickerTrigger> createState() => _NvTimePickerTriggerState();
}

final class _NvTimePickerTriggerState extends State<_NvTimePickerTrigger> {
  bool _dialogOpen = false;
  int _openEpoch = 0;

  @override
  void didUpdateWidget(covariant _NvTimePickerTrigger oldWidget) {
    super.didUpdateWidget(oldWidget);
    final next = widget.snapshot;
    if (oldWidget.snapshot.nodeId != next.nodeId ||
        !next.visible ||
        next.disabled ||
        next.pointerEventsNone) {
      _openEpoch++;
    }
  }

  static FontWeight _fontWeight(int w) {
    if (w >= 800) return FontWeight.w800;
    if (w >= 700) return FontWeight.w700;
    if (w >= 600) return FontWeight.w600;
    if (w >= 500) return FontWeight.w500;
    if (w <= 300) return FontWeight.w300;
    return FontWeight.w400;
  }

  Future<void> _openPicker(bool effectiveDark) async {
    if (_dialogOpen) return;
    if (Navigator.maybeOf(context) == null ||
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) == null) {
      return;
    }
    final snap = widget.snapshot;
    final epoch = _openEpoch;
    final openNodeId = snap.nodeId;
    final int initSecs;
    if (unpackTime(snap.value) != null) {
      initSecs = clampTime(snap.value, snap.min, snap.max);
    } else {
      final now = DateTime.now();
      final nowSecs = packTime(now.hour, now.minute, 0) ?? 0;
      initSecs = clampTime(nowSecs, snap.min, snap.max);
    }
    final hms = unpackTime(initSecs) ?? (hour: 0, minute: 0, second: 0);
    final initialTime = TimeOfDay(hour: hms.hour, minute: hms.minute);

    _dialogOpen = true;
    final TimeOfDay? picked;
    try {
      picked = await showTimePicker(
        context: context,
        initialTime: initialTime,
        builder: (BuildContext dialogContext, Widget? child) {
          final mq = MediaQuery.of(dialogContext).copyWith(alwaysUse24HourFormat: snap.use24h);
          final theme = effectiveDark
              ? ThemeData.dark(useMaterial3: true)
              : ThemeData.light(useMaterial3: true);
          return MediaQuery(
            data: mq,
            child: Theme(
              data: theme,
              child: Directionality(
                textDirection: snap.isRtl ? TextDirection.rtl : TextDirection.ltr,
                child: child!,
              ),
            ),
          );
        },
      );
    } finally {
      _dialogOpen = false;
    }
    if (!mounted || picked == null || widget.controller.isDisposed || epoch != _openEpoch) return;
    final latest = widget.snapshot;
    if (latest.nodeId != openNodeId || !latest.visible || latest.disabled || latest.pointerEventsNone) {
      return;
    }
    final raw = packTime(picked.hour, picked.minute, 0);
    if (raw == null) return;
    final clamped = clampTime(raw, latest.min, latest.max);
    if (clamped == nvTimeNone || clamped == latest.value) return;
    widget.controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.table(
        TimePickerTable.key,
        TimePickerTable.eventChange,
        nodeId: latest.nodeId,
        payload: <int>[encodeTimePayload(clamped), 0, 0, 0, 0, 0],
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  @override
  Widget build(BuildContext context) {
    final snapshot = widget.snapshot;
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final effectiveDark = snapshot.colorScheme == NvColorSchemeHint.dark ||
        (snapshot.colorScheme == NvColorSchemeHint.auto && hostDark);
    final useHostDark = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;

    final surfaceRgba = (!st.hasExplicitBg && useHostDark)
        ? nvTimePickerSurfaceRgba(dark: true)
        : st.surfaceRgba;
    final borderRgba = (!st.hasExplicitBorder && !snapshot.hasTint && useHostDark)
        ? nvTimePickerBorderRgba(dark: true)
        : st.borderRgba;
    final textRgba = (!snapshot.hasExplicitTextColor && useHostDark)
        ? nvTimePickerTextRgba(dark: true)
        : st.textRgba;
    final placeholderRgba =
        useHostDark ? nvTimePickerPlaceholderRgba(dark: true) : st.placeholderRgba;
    final iconRgba = (!snapshot.hasTint && useHostDark)
        ? nvTimePickerIconRgba(dark: true)
        : st.iconRgba;

    final enabled = snapshot.visible && !snapshot.disabled;
    final canOpenDialog = Navigator.maybeOf(context) != null &&
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) != null;
    final interactive = enabled && !snapshot.pointerEventsNone && canOpenDialog;
    final formatted = formatDisplayTime(
      snapshot.value,
      use24h: snapshot.use24h,
      includeSeconds: showsSeconds(snapshot.stepSeconds),
    );
    final displayText = formatted ?? snapshot.placeholder;
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;
    final fontWeight = _fontWeight(snapshot.fontWeight);
    final rawFamily = snapshot.textStyle.fontFamily;
    final fontFamily = (rawFamily != null && rawFamily.isNotEmpty) ? rawFamily : null;

    final trigger = Directionality(
      textDirection: textDir,
      child: Material(
        color: nvColor(surfaceRgba),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(st.radius),
          side: BorderSide(color: nvColor(borderRgba), width: st.borderWidth),
        ),
        clipBehavior: Clip.hardEdge,
        child: InkWell(
          onTap: interactive ? () => _openPicker(effectiveDark) : null,
          child: Padding(
            padding: EdgeInsets.symmetric(horizontal: nvTimePickerPaddingX),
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
                      color: nvColor(formatted != null ? textRgba : placeholderRgba),
                    ),
                  ),
                ),
                const SizedBox(width: 6.0),
                SizedBox(
                  width: nvTimePickerIconSize,
                  height: nvTimePickerIconSize,
                  child: CustomPaint(
                    painter: _ClockGlyphPainter(nvColor(iconRgba)),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(absorbing: !enabled, child: trigger),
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
