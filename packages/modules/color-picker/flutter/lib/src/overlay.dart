/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.color_picker`
/// ([ColorPickerTable]): renders a rounded swatch trigger (with alpha checkerboard and
/// optional hex readout when wide) that opens a Material [AlertDialog] with preset
/// swatches + RGB(A) [Slider]s, emitting `ColorPickerTable.eventChange` on live edits
/// and `ColorPickerTable.eventCommit` on OK.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:nativeview_color_picker_dart/nativeview_color_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';
import 'table_painter.dart';

/// Frame-independent snapshot of one live `nv.color_picker` node.
final class NvColorPickerOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvColorPickerOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.valueRgba,
    required this.supportsAlpha,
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

  final int valueRgba;
  final bool supportsAlpha;
  final String label;
  final bool isRtl;
  final NvResolvedColorPickerStyle style;
  final double fontSize;
  final int fontWeight;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final bool hasExplicitTextColor;

  int get effectiveValueRgba => normalizeColorAlpha(valueRgba, supportsAlpha: supportsAlpha);
  String get hexLabel => formatPickerHex(valueRgba, supportsAlpha: supportsAlpha);

  @override
  bool operator ==(Object other) =>
      other is NvColorPickerOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.valueRgba == valueRgba &&
      other.supportsAlpha == supportsAlpha &&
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
        valueRgba,
        supportsAlpha,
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

/// Interactive Flutter widget overlay for `nv.color_picker`.
final class NvColorPickerFlutterOverlay extends NvTableOverlay<NvColorPickerOverlaySnapshot> {
  const NvColorPickerFlutterOverlay();

  @override
  Key64 get tableKey => ColorPickerTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  bool ownsNativePointer(NvColorPickerOverlaySnapshot snapshot) =>
      snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final w = NvColorPickerPolicy.colorPickerDefaultWidthPx.toDouble();
    final h = NvColorPickerPolicy.colorPickerDefaultHeightPx.toDouble();
    final sz = input.measureClampedBox(w, h, minWidth: w);
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvColorPickerOverlaySnapshot? capture(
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
    if (colorPickerHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeColorPickerNode(tree, table, row, index, coreDisabledOverride: disabled);
    return NvColorPickerOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: decoded.style.effectiveDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      valueRgba: decoded.valueRgba,
      supportsAlpha: decoded.supportsAlpha,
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
    NvColorPickerOverlaySnapshot snapshot,
  ) {
    return _NvColorPickerTrigger(controller: controller, snapshot: snapshot);
  }
}

final class _SwatchBoxPainter extends CustomPainter {
  const _SwatchBoxPainter({
    required this.colorRgba,
    required this.radius,
    required this.checkerSize,
    required this.checkerLightRgba,
    required this.checkerDarkRgba,
    required this.borderRgba,
  });

  final int colorRgba;
  final double radius;
  final double checkerSize;
  final int checkerLightRgba;
  final int checkerDarkRgba;
  final int borderRgba;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.width <= 0.0 || size.height <= 0.0) return;
    final rect = Offset.zero & size;
    final r = radius.clamp(0.0, math.min(size.width * 0.5, size.height * 0.5)).toDouble();
    if (colorAlpha(colorRgba) < 0xFF) {
      paintColorCheckerboard(canvas, rect, r, checkerSize, checkerLightRgba, checkerDarkRgba);
    }
    if (colorAlpha(colorRgba) > 0) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(rect, Radius.circular(r)),
        Paint()..color = nvColor(colorRgba),
      );
    }
    final inset = Rect.fromLTWH(0.5, 0.5, math.max(0.0, size.width - 1.0), math.max(0.0, size.height - 1.0));
    canvas.drawRRect(
      RRect.fromRectAndRadius(inset, Radius.circular(math.max(0.0, r - 0.5))),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.0
        ..color = nvColor(borderRgba).withValues(alpha: 120.0 / 255.0),
    );
  }

  @override
  bool shouldRepaint(_SwatchBoxPainter oldDelegate) =>
      oldDelegate.colorRgba != colorRgba ||
      oldDelegate.radius != radius ||
      oldDelegate.checkerSize != checkerSize ||
      oldDelegate.checkerLightRgba != checkerLightRgba ||
      oldDelegate.checkerDarkRgba != checkerDarkRgba ||
      oldDelegate.borderRgba != borderRgba;
}

final class _NvColorPickerTrigger extends StatefulWidget {
  const _NvColorPickerTrigger({required this.controller, required this.snapshot});

  final NvCanvasController controller;
  final NvColorPickerOverlaySnapshot snapshot;

  @override
  State<_NvColorPickerTrigger> createState() => _NvColorPickerTriggerState();
}

final class _NvColorPickerTriggerState extends State<_NvColorPickerTrigger> {
  bool _dialogOpen = false;
  NavigatorState? _dialogNavigator;
  DialogRoute<int>? _dialogRoute;
  void Function(int valueRgba, bool supportsAlpha)? _syncDialogValue;

  void _dismissDialogIfOpen() {
    final nav = _dialogNavigator;
    final route = _dialogRoute;
    _dialogNavigator = null;
    _dialogRoute = null;
    _syncDialogValue = null;
    _dialogOpen = false;
    if (nav != null && route != null && route.isActive && nav.mounted) {
      nav.removeRoute(route);
    }
  }

  @override
  void didUpdateWidget(covariant _NvColorPickerTrigger oldWidget) {
    super.didUpdateWidget(oldWidget);
    final next = widget.snapshot;
    final stillInteractive = next.visible && !next.disabled && !next.pointerEventsNone;
    if (_dialogOpen && !stillInteractive) {
      _dismissDialogIfOpen();
    } else if (_dialogOpen &&
        (oldWidget.snapshot.effectiveValueRgba != next.effectiveValueRgba ||
            oldWidget.snapshot.supportsAlpha != next.supportsAlpha)) {
      _syncDialogValue?.call(next.effectiveValueRgba, next.supportsAlpha);
    }
  }

  @override
  void dispose() {
    _dismissDialogIfOpen();
    super.dispose();
  }

  void _emitEvent(int eventId, int colorRgba) {
    if (!mounted || widget.controller.isDisposed) return;
    final latest = widget.snapshot;
    if (!latest.visible || latest.disabled || latest.pointerEventsNone) return;
    final encoded = encodeColorPayload(colorRgba, supportsAlpha: latest.supportsAlpha);
    widget.controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.table(
        ColorPickerTable.key,
        eventId,
        nodeId: latest.nodeId,
        payload: <int>[encoded, 0, 0, 0, 0, 0],
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  Future<void> _openDialog() async {
    if (_dialogOpen) return;
    final nav = Navigator.maybeOf(context);
    if (nav == null ||
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) == null) {
      return;
    }
    final snap = widget.snapshot;
    final st = snap.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final isDark = snap.colorScheme == NvColorSchemeHint.dark ||
        (snap.colorScheme == NvColorSchemeHint.auto && hostDark);
    final checkerLight = nvColorPickerCheckerLightRgba(dark: isDark);
    final checkerDark = nvColorPickerCheckerDarkRgba(dark: isDark);
    final borderRgba = nvColorPickerBorderRgba(dark: isDark);
    final dialogSurface = nvColor(nvColorPickerSurfaceRgba(dark: isDark));
    final dialogText = nvColor(nvColorPickerTextRgba(dark: isDark));
    final dialogDir = snap.isRtl ? TextDirection.rtl : TextDirection.ltr;

    var current = snap.effectiveValueRgba;
    var supportsAlpha = snap.supportsAlpha;

    final route = DialogRoute<int>(
      context: context,
      builder: (dialogCtx) {
        return StatefulBuilder(
          builder: (ctx, setDialogState) {
            _syncDialogValue = (int nextVal, bool nextAlpha) {
              if (!ctx.mounted) return;
              setDialogState(() {
                supportsAlpha = nextAlpha;
                current = normalizeColorAlpha(nextVal, supportsAlpha: nextAlpha);
              });
            };
            void updateColor(int next) {
              final normalized = normalizeColorAlpha(next, supportsAlpha: supportsAlpha);
              if (normalized == current) return;
              setDialogState(() => current = normalized);
              _emitEvent(ColorPickerTable.eventChange, normalized);
            }

            final r = colorRed(current);
            final g = colorGreen(current);
            final b = colorBlue(current);
            final a = colorAlpha(current);
            final hex = formatPickerHex(current, supportsAlpha: supportsAlpha);
            final baseTheme = Theme.of(ctx);
            final dialogTheme = baseTheme.copyWith(
              brightness: isDark ? Brightness.dark : Brightness.light,
              colorScheme: isDark ? const ColorScheme.dark() : const ColorScheme.light(),
            );

            return Theme(
              data: dialogTheme,
              child: Directionality(
                textDirection: dialogDir,
                child: AlertDialog(
                  backgroundColor: dialogSurface,
                  titleTextStyle: TextStyle(
                    fontSize: 18.0,
                    fontWeight: FontWeight.w600,
                    color: dialogText,
                  ),
                  contentTextStyle: TextStyle(fontSize: 14.0, color: dialogText),
                  title: Text(snap.label.isNotEmpty ? snap.label : 'Color'),
                  content: SingleChildScrollView(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: <Widget>[
                        Row(
                          children: <Widget>[
                            SizedBox(
                              width: 48.0,
                              height: 36.0,
                              child: CustomPaint(
                                painter: _SwatchBoxPainter(
                                  colorRgba: current,
                                  radius: 6.0,
                                  checkerSize: st.checkerSize,
                                  checkerLightRgba: checkerLight,
                                  checkerDarkRgba: checkerDark,
                                  borderRgba: borderRgba,
                                ),
                              ),
                            ),
                            const SizedBox(width: 12.0),
                            Text(
                              hex,
                              style: TextStyle(
                                fontFamily: 'monospace',
                                fontSize: 14.0,
                                fontWeight: FontWeight.w600,
                                color: dialogText,
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 12.0),
                        Wrap(
                          spacing: 8.0,
                          runSpacing: 8.0,
                          children: <Widget>[
                            for (final swatch in nvColorPickerPresetSwatches)
                              Semantics(
                                label: formatHexRgb(swatch),
                                button: true,
                                child: InkWell(
                                  key: ValueKey<int>(swatch),
                                  borderRadius: BorderRadius.circular(4.0),
                                  onTap: () => updateColor(
                                    packColorRgba(
                                      colorRed(swatch),
                                      colorGreen(swatch),
                                      colorBlue(swatch),
                                      supportsAlpha ? a : 0xFF,
                                    ),
                                  ),
                                  child: SizedBox(
                                    width: 28.0,
                                    height: 28.0,
                                    child: CustomPaint(
                                      painter: _SwatchBoxPainter(
                                        colorRgba: swatch,
                                        radius: 4.0,
                                        checkerSize: st.checkerSize,
                                        checkerLightRgba: checkerLight,
                                        checkerDarkRgba: checkerDark,
                                        borderRgba: borderRgba,
                                      ),
                                    ),
                                  ),
                                ),
                              ),
                          ],
                        ),
                        const SizedBox(height: 12.0),
                        _channelSlider('R', r, dialogText, (v) => updateColor(packColorRgba(v, g, b, a))),
                        _channelSlider('G', g, dialogText, (v) => updateColor(packColorRgba(r, v, b, a))),
                        _channelSlider('B', b, dialogText, (v) => updateColor(packColorRgba(r, g, v, a))),
                        if (supportsAlpha)
                          _channelSlider('A', a, dialogText, (v) => updateColor(packColorRgba(r, g, b, v))),
                      ],
                    ),
                  ),
                  actions: <Widget>[
                    TextButton(
                      onPressed: () => Navigator.of(dialogCtx).pop(),
                      child: const Text('Cancel'),
                    ),
                    TextButton(
                      onPressed: () => Navigator.of(dialogCtx).pop(current),
                      child: const Text('OK'),
                    ),
                  ],
                ),
              ),
            );
          },
        );
      },
    );

    _dialogOpen = true;
    _dialogNavigator = nav;
    _dialogRoute = route;
    int? committed;
    try {
      committed = await nav.push<int>(route);
    } finally {
      if (_dialogRoute == route) {
        _dialogOpen = false;
        _dialogNavigator = null;
        _dialogRoute = null;
        _syncDialogValue = null;
      }
    }
    if (!mounted || committed == null || widget.controller.isDisposed) return;
    _emitEvent(ColorPickerTable.eventCommit, committed);
  }

  Widget _channelSlider(String channel, int value, Color textColor, ValueChanged<int> onChanged) {
    final style = TextStyle(color: textColor);
    return Row(
      children: <Widget>[
        SizedBox(width: 20.0, child: Text(channel, style: style)),
        Expanded(
          child: Slider(
            value: value.toDouble(),
            min: 0.0,
            max: 255.0,
            divisions: 255,
            label: '$channel: $value',
            onChanged: (v) => onChanged(v.round().clamp(0, 255)),
          ),
        ),
        SizedBox(width: 32.0, child: Text('$value', textAlign: TextAlign.end, style: style)),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final snapshot = widget.snapshot;
    final st = snapshot.style;
    final hostDark = Theme.of(context).brightness == Brightness.dark;
    final useHostDark = snapshot.colorScheme == NvColorSchemeHint.auto && hostDark;

    final surfaceRgba =
        (!st.hasExplicitBg && useHostDark) ? nvColorPickerSurfaceRgba(dark: true) : st.surfaceRgba;
    final borderRgba = (!st.hasExplicitBorder && !snapshot.hasTint && useHostDark)
        ? nvColorPickerBorderRgba(dark: true)
        : st.borderRgba;
    final textRgba = (!snapshot.hasExplicitTextColor && useHostDark)
        ? nvColorPickerTextRgba(dark: true)
        : st.textRgba;
    final checkerLight =
        useHostDark ? nvColorPickerCheckerLightRgba(dark: true) : st.checkerLightRgba;
    final checkerDark =
        useHostDark ? nvColorPickerCheckerDarkRgba(dark: true) : st.checkerDarkRgba;

    final enabled = snapshot.visible && !snapshot.disabled;
    final canOpen = Navigator.maybeOf(context) != null &&
        Localizations.of<MaterialLocalizations>(context, MaterialLocalizations) != null;
    final interactive = enabled && !snapshot.pointerEventsNone && canOpen;
    final value = snapshot.effectiveValueRgba;
    final showHex = snapshot.rect.width >= nvHexReadoutMinPx;
    final swatchR = st.radius == 0.0 ? 0.0 : math.max(2.0, st.radius - 2.0);
    final textDir = snapshot.isRtl ? TextDirection.rtl : TextDirection.ltr;

    final swatchPaint = CustomPaint(
      painter: _SwatchBoxPainter(
        colorRgba: value,
        radius: swatchR,
        checkerSize: st.checkerSize,
        checkerLightRgba: checkerLight,
        checkerDarkRgba: checkerDark,
        borderRgba: borderRgba,
      ),
    );

    final Widget inner;
    if (showHex) {
      inner = LayoutBuilder(
        builder: (context, constraints) {
          final sw = constraints.maxHeight.isFinite
              ? math.max(0.0, math.min(22.0, constraints.maxHeight))
              : 22.0;
          return Row(
            children: <Widget>[
              SizedBox(width: sw, height: sw, child: swatchPaint),
              const SizedBox(width: 8.0),
              Expanded(
                child: Text(
                  snapshot.hexLabel,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontFamily: 'monospace',
                    fontSize: snapshot.fontSize,
                    color: nvColor(textRgba),
                  ),
                ),
              ),
            ],
          );
        },
      );
    } else {
      inner = SizedBox.expand(child: swatchPaint);
    }

    final trigger = Directionality(
      textDirection: textDir,
      child: Material(
        color: nvColor(surfaceRgba),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(st.radius),
          side: BorderSide(color: nvColor(borderRgba), width: st.borderWidth),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: interactive ? _openDialog : null,
          child: Padding(
            padding: const EdgeInsets.all(3.0),
            child: inner,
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
      value: snapshot.hexLabel,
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
