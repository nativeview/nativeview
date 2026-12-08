/// Pluggable Flutter [NvTableOverlay] leaf for `nv.progress` ([ProgressTable]): mounts a real
/// Flutter [LinearProgressIndicator] (determinate, `countsDown`, indeterminate, and 1 Hz live
/// timer-interval), owns box chrome so `NvScenePainter` never paints duplicate background/borders
/// beneath it, preserves `AccessibilityTable.label`/`hint` via [Semantics], wraps disabled nodes
/// in [AbsorbPointer], and defers cleanly when visual children exist.
library;

import 'dart:async' show Timer;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_progress_dart/nativeview_progress_dart.dart';

import 'resolve.dart';

/// Frame-independent snapshot of one live `nv.progress` node captured by [NvProgressFlutterOverlay].
final class NvProgressOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvProgressOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.value,
    required this.total,
    required this.indeterminate,
    required this.countsDown,
    required this.timerStartS,
    required this.timerEndS,
    required this.fgRgba,
    required this.trackRgba,
    required this.hasExplicitOpacity,
    required this.opacity,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final double value;
  final double total;
  final bool indeterminate;
  final bool countsDown;
  final BigInt timerStartS;
  final BigInt timerEndS;
  final int fgRgba;
  final int trackRgba;
  final bool hasExplicitOpacity;
  final double opacity;
  final String a11yLabel;
  final String a11yHint;

  bool get isTimeVarying => !indeterminate && timerEndS > timerStartS;

  @override
  bool operator ==(Object other) =>
      other is NvProgressOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.value == value &&
      other.total == total &&
      other.indeterminate == indeterminate &&
      other.countsDown == countsDown &&
      other.timerStartS == timerStartS &&
      other.timerEndS == timerEndS &&
      other.fgRgba == fgRgba &&
      other.trackRgba == trackRgba &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.opacity == opacity &&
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
        total,
        indeterminate,
        countsDown,
        timerStartS,
        timerEndS,
        fgRgba,
        trackRgba,
        hasExplicitOpacity,
        opacity,
        a11yLabel,
        a11yHint,
      );
}

/// Flutter widget overlay for `nv.progress`, mounted via [NvCanvasView.overlays].
final class NvProgressFlutterOverlay extends NvTableOverlay<NvProgressOverlaySnapshot> {
  const NvProgressFlutterOverlay({
    int Function()? nowEpochSeconds,
    Duration tickInterval = const Duration(seconds: 1),
  })  : _nowEpochSeconds = nowEpochSeconds,
        _tickInterval = tickInterval;

  /// Creates an overlay pinned to [epochSeconds] for deterministic tests and snapshots (no live timer).
  NvProgressFlutterOverlay.fixedNow(int epochSeconds)
      : _nowEpochSeconds = (() => epochSeconds),
        _tickInterval = null;

  final int Function()? _nowEpochSeconds;
  final Duration? _tickInterval;

  @override
  Key64 get tableKey => ProgressTable.key;

  @override
  bool get ownsBoxChrome => true;

  @override
  bool get hasLeafMeasurer => true;

  @override
  Size? measureLeaf(NvLeafMeasureInput input, NvLeafTextMeasurer textMeasurer) {
    if (input.hasVisualChildren) return null;
    final sz = input.measureClampedBox(
      NvProgressPolicy.progressDefaultWidthPx.toDouble(),
      NvProgressPolicy.progressDefaultHeightPx.toDouble(),
      minWidth: 0.0,
    );
    return sz == null ? null : Size(sz.width, sz.height);
  }

  @override
  NvProgressOverlaySnapshot? capture(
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
    if (progressHasVisualChildren(tree, index)) {
      return null;
    }
    final decoded = decodeProgressNode(tree, table, row, index);
    return NvProgressOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      value: decoded.value,
      total: decoded.total,
      indeterminate: decoded.indeterminate,
      countsDown: decoded.countsDown,
      timerStartS: decoded.timerStartS,
      timerEndS: decoded.timerEndS,
      fgRgba: decoded.fgRgba,
      trackRgba: decoded.trackRgba,
      hasExplicitOpacity: decoded.hasExplicitOpacity,
      opacity: decoded.opacity,
      a11yLabel: decoded.a11yLabel,
      a11yHint: decoded.a11yHint,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvProgressOverlaySnapshot snapshot,
  ) {
    return _NvProgressOverlayWidget(
      snapshot: snapshot,
      nowEpochSeconds: _nowEpochSeconds,
      tickInterval: _tickInterval,
    );
  }
}

final class _NvProgressOverlayWidget extends StatefulWidget {
  const _NvProgressOverlayWidget({
    required this.snapshot,
    required this.nowEpochSeconds,
    required this.tickInterval,
  });

  final NvProgressOverlaySnapshot snapshot;
  final int Function()? nowEpochSeconds;
  final Duration? tickInterval;

  @override
  State<_NvProgressOverlayWidget> createState() => _NvProgressOverlayWidgetState();
}

final class _NvProgressOverlayWidgetState extends State<_NvProgressOverlayWidget> {
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _syncTimer();
  }

  @override
  void didUpdateWidget(covariant _NvProgressOverlayWidget oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.tickInterval != widget.tickInterval) {
      _cancelTimer();
    }
    _syncTimer();
  }

  @override
  void dispose() {
    _cancelTimer();
    super.dispose();
  }

  void _cancelTimer() {
    _timer?.cancel();
    _timer = null;
  }

  void _syncTimer() {
    final interval = widget.tickInterval;
    final snap = widget.snapshot;
    if (interval == null || !snap.isTimeVarying) {
      _cancelTimer();
      return;
    }
    final nowS = nvCurrentEpochS(widget.nowEpochSeconds);
    if (nowS >= snap.timerEndS) {
      _cancelTimer();
      return;
    }
    _timer ??= Timer.periodic(interval, (_) {
      if (!mounted) {
        _cancelTimer();
        return;
      }
      final curS = nvCurrentEpochS(widget.nowEpochSeconds);
      if (curS >= widget.snapshot.timerEndS) {
        _cancelTimer();
      }
      setState(() {});
    });
  }

  @override
  Widget build(BuildContext context) {
    final snap = widget.snapshot;
    final double? fraction;
    if (snap.indeterminate) {
      fraction = null;
    } else if (snap.isTimeVarying) {
      final nowS = nvCurrentEpochS(widget.nowEpochSeconds);
      fraction = computeProgressFraction(
        value: snap.value,
        total: snap.total,
        indeterminate: false,
        countsDown: snap.countsDown,
        timerStartS: snap.timerStartS,
        timerEndS: snap.timerEndS,
        nowEpochS: nowS,
      );
    } else {
      fraction = computeProgressFraction(
        value: snap.value,
        total: snap.total,
        indeterminate: false,
        countsDown: snap.countsDown,
        timerStartS: BigInt.zero,
        timerEndS: BigInt.zero,
        nowEpochS: BigInt.zero,
      );
    }

    final barH = snap.rect.height > 0.0 && snap.rect.height <= 12.0 ? snap.rect.height : 8.0;
    final indicator = Theme(
      data: Theme.of(context).copyWith(visualDensity: VisualDensity.standard),
      child: Center(
        child: LinearProgressIndicator(
          value: fraction,
          color: nvColor(snap.fgRgba),
          backgroundColor: nvColor(snap.trackRgba),
          minHeight: barH,
          borderRadius: BorderRadius.circular(barH * 0.5),
        ),
      ),
    );

    Widget wrapped = SizedBox.expand(
      child: AbsorbPointer(
        absorbing: snap.disabled,
        child: indicator,
      ),
    );

    final semanticLabel = snap.a11yLabel.isNotEmpty ? snap.a11yLabel : null;
    final semanticHint = snap.a11yHint.isNotEmpty ? snap.a11yHint : null;
    if (semanticLabel != null || semanticHint != null) {
      final semanticValue = fraction != null ? '${(fraction * 100).round()}%' : null;
      wrapped = Semantics(
        container: true,
        label: semanticLabel,
        hint: semanticHint,
        value: semanticValue,
        excludeSemantics: true,
        child: wrapped,
      );
    }

    if (snap.hasExplicitOpacity && snap.opacity < 1.0) {
      wrapped = Opacity(opacity: snap.opacity.clamp(0.0, 1.0), child: wrapped);
    }
    return wrapped;
  }
}
