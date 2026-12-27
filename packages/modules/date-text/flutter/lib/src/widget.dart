/// Standalone Flutter [NvDateText] widget rendering live countdowns, timers, relative
/// durations, and UTC dates/times via [DateTextCanvasPainter] with zero NativeView scene
/// or controller dependency.
library;

import 'dart:async' show Timer;

import 'package:flutter/widgets.dart';
import 'package:nativeview_date_text_dart/nativeview_date_text_dart.dart';

import 'canvas_painter.dart';

/// Standalone live date / countdown / timer text widget.
final class NvDateText extends StatefulWidget {
  const NvDateText({
    this.startEpochS = 0,
    this.targetEpochS = 0,
    this.mode = NvDateTextMode.timer,
    this.relativeStyle = NvRelativeTimestampStyle.compact,
    this.fallback = '',
    this.timeZone = '',
    this.locale = '',
    this.style,
    this.textAlign = TextAlign.start,
    this.borderRadius = 0.0,
    this.nowEpochSeconds,
    this.tickInterval = const Duration(seconds: 1),
    super.key,
  });

  /// Creates an [NvDateText] from Unix epoch milliseconds (floor-divided to whole seconds).
  factory NvDateText.epochMs({
    int startEpochMs = 0,
    int targetEpochMs = 0,
    int mode = NvDateTextMode.timer,
    String fallback = '',
    TextStyle? style,
    TextAlign textAlign = TextAlign.start,
    double borderRadius = 0.0,
    int Function()? nowEpochSeconds,
    Duration tickInterval = const Duration(seconds: 1),
    Key? key,
  }) {
    return NvDateText(
      startEpochS: _floorDiv1000(startEpochMs),
      targetEpochS: _floorDiv1000(targetEpochMs),
      mode: mode,
      fallback: fallback,
      style: style,
      textAlign: textAlign,
      borderRadius: borderRadius,
      nowEpochSeconds: nowEpochSeconds,
      tickInterval: tickInterval,
      key: key,
    );
  }

  /// Creates an [NvDateText] pinned to [epochSeconds] for deterministic rendering/tests.
  factory NvDateText.fixedNow({
    required int epochSeconds,
    int startEpochS = 0,
    int targetEpochS = 0,
    int mode = NvDateTextMode.timer,
    String fallback = '',
    TextStyle? style,
    TextAlign textAlign = TextAlign.start,
    double borderRadius = 0.0,
    Key? key,
  }) {
    return NvDateText(
      startEpochS: startEpochS,
      targetEpochS: targetEpochS,
      mode: mode,
      fallback: fallback,
      style: style,
      textAlign: textAlign,
      borderRadius: borderRadius,
      nowEpochSeconds: () => epochSeconds,
      tickInterval: Duration.zero,
      key: key,
    );
  }

  static int _floorDiv1000(int ms) {
    final q = ms ~/ 1000;
    final r = ms.remainder(1000);
    return r < 0 ? q - 1 : q;
  }

  /// Optional inclusive start anchor in Unix epoch seconds (`0` = unset).
  final int startEpochS;

  /// Target or display timestamp in Unix epoch seconds (`0` = unset).
  final int targetEpochS;

  /// Formatting mode (`NvDateTextMode.*`).
  final int mode;

  /// Relative presentation style (`NvRelativeTimestampStyle.*`).
  final int relativeStyle;

  /// Verbatim fallback text when required anchors are unset.
  final String fallback;

  /// Optional timezone (`""` = UTC, `"local"`, or fixed offset `"±HH:MM"`).
  final String timeZone;

  /// Optional BCP-47 locale tag (`""` = English default).
  final String locale;

  /// Optional text style (merged with `DefaultTextStyle.of(context).style`).
  final TextStyle? style;

  /// Horizontal text alignment.
  final TextAlign textAlign;

  /// Optional clip corner radius.
  final double borderRadius;

  /// Optional injectable clock returning Unix epoch seconds.
  final int Function()? nowEpochSeconds;

  /// Live repaint interval (`Duration.zero` disables periodic ticking).
  final Duration tickInterval;

  @override
  State<NvDateText> createState() => _NvDateTextState();
}

final class _NvDateTextState extends State<NvDateText> {
  Timer? _timer;

  bool get _isLive =>
      widget.tickInterval > Duration.zero &&
      isDateTextTimeVarying(
        startEpochS: BigInt.from(widget.startEpochS),
        targetEpochS: BigInt.from(widget.targetEpochS),
        mode: widget.mode,
        fallback: widget.fallback,
      );

  BigInt _nowEpochS() {
    final fn = widget.nowEpochSeconds;
    if (fn != null) return BigInt.from(fn());
    return BigInt.from(DateTime.now().millisecondsSinceEpoch ~/ 1000);
  }

  String _formattedText() {
    return formatDateText(
      startEpochS: BigInt.from(widget.startEpochS),
      targetEpochS: BigInt.from(widget.targetEpochS),
      mode: widget.mode,
      relativeStyle: widget.relativeStyle,
      timeZone: widget.timeZone,
      locale: widget.locale,
      fallback: widget.fallback,
      nowEpochS: _nowEpochS(),
    );
  }

  void _syncTimer() {
    _timer?.cancel();
    _timer = null;
    if (!_isLive) return;
    final delayMs = nextDateTextChangeMs(
      startEpochS: BigInt.from(widget.startEpochS),
      targetEpochS: BigInt.from(widget.targetEpochS),
      mode: widget.mode,
      relativeStyle: widget.relativeStyle,
      timeZone: widget.timeZone,
      fallback: widget.fallback,
      nowEpochS: _nowEpochS(),
    );
    if (delayMs == null) return;
    final dur = widget.tickInterval.inMilliseconds > delayMs
        ? widget.tickInterval
        : Duration(milliseconds: delayMs);
    _timer = Timer(dur, () {
      _timer = null;
      if (!mounted) return;
      setState(() {});
      _syncTimer();
    });
  }

  @override
  void initState() {
    super.initState();
    _syncTimer();
  }

  @override
  void didUpdateWidget(covariant NvDateText oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.tickInterval != widget.tickInterval) {
      _timer?.cancel();
      _timer = null;
    }
    _syncTimer();
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final text = _formattedText();
    final baseStyle = DefaultTextStyle.of(context).style;
    final resolvedStyle = baseStyle.merge(widget.style).copyWith(
      fontFeatures: const <FontFeature>[FontFeature.tabularFigures()],
    );
    final dir = Directionality.maybeOf(context) ?? TextDirection.ltr;

    final anchor = widget.targetEpochS != 0 ? widget.targetEpochS : widget.startEpochS;
    final tip = anchor != 0
        ? formatDateTextTooltip(BigInt.from(anchor), timeZone: widget.timeZone, locale: widget.locale)
        : null;

    return Semantics(
      label: text.isNotEmpty ? text : null,
      hint: tip,
      child: CustomPaint(
        painter: _NvDateTextCustomPainter(
          text: text,
          style: resolvedStyle,
          textAlign: widget.textAlign,
          textDirection: dir,
          borderRadius: widget.borderRadius,
        ),
        size: Size.infinite,
      ),
    );
  }
}

final class _NvDateTextCustomPainter extends CustomPainter {
  const _NvDateTextCustomPainter({
    required this.text,
    required this.style,
    required this.textAlign,
    required this.textDirection,
    required this.borderRadius,
  });

  static const DateTextCanvasPainter _shared = DateTextCanvasPainter();

  final String text;
  final TextStyle style;
  final TextAlign textAlign;
  final TextDirection textDirection;
  final double borderRadius;

  @override
  void paint(Canvas canvas, Size size) {
    _shared.paint(
      canvas: canvas,
      rect: Offset.zero & size,
      text: text,
      textStyle: style,
      textAlign: textAlign,
      textDirection: textDirection,
      borderRadius: borderRadius,
    );
  }

  @override
  bool shouldRepaint(_NvDateTextCustomPainter oldDelegate) =>
      oldDelegate.text != text ||
      oldDelegate.style != style ||
      oldDelegate.textAlign != textAlign ||
      oldDelegate.textDirection != textDirection ||
      oldDelegate.borderRadius != borderRadius;
}
