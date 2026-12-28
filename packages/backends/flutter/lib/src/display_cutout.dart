/// iOS landscape display-cutout edge probe (`io.github.nativeview/window_display_cutout`) and
/// `FlutterView` window-metrics snapshot helpers used by [NvCanvasView].
library;

import 'dart:ui' show FlutterView, Size;

import 'package:flutter/services.dart' show MethodChannel, MissingPluginException, PlatformException;
import 'package:nativeview_host/nativeview_host.dart';

/// Native iOS plugin channel querying which screen edge holds the sensor housing in landscape.
///
/// Method `getLandscapeCutoutEdge` returns `'left'`, `'right'`, or `'none'`.
const MethodChannel nvDisplayCutoutChannel = MethodChannel('io.github.nativeview/window_display_cutout');

/// Parses a `getLandscapeCutoutEdge` reply into [NvDisplayCutoutEdge], or `null` if malformed.
///
/// Accepts canonical cutout edges (`'left'`, `'right'`, `'none'`), UIKit `UIInterfaceOrientation`
/// names (`'landscapeLeft'` -> sensors on right, `'landscapeRight'` -> sensors on left,
/// `'portrait'` -> none), or raw [NvDisplayCutoutEdge.code] integers.
NvDisplayCutoutEdge? parsePlatformLandscapeCutoutEdge(Object? raw) {
  if (raw is String) {
    return switch (raw) {
      'left' || 'landscapeRight' => NvDisplayCutoutEdge.left,
      'right' || 'landscapeLeft' => NvDisplayCutoutEdge.right,
      'none' || 'portrait' || 'portraitUpsideDown' || 'unknown' => NvDisplayCutoutEdge.none,
      _ => null,
    };
  }
  if (raw is int) return NvDisplayCutoutEdge.fromCode(raw);
  return null;
}

/// Queries [channel] for the active iOS landscape cutout edge (`unsupported: true` when no plugin
/// is registered so callers avoid repeated steady-state probes).
Future<({NvDisplayCutoutEdge? edge, bool unsupported})> queryPlatformLandscapeCutoutEdge({
  MethodChannel channel = nvDisplayCutoutChannel,
}) async {
  try {
    final raw = await channel.invokeMethod<Object?>('getLandscapeCutoutEdge');
    return (edge: parsePlatformLandscapeCutoutEdge(raw), unsupported: false);
  } on MissingPluginException {
    return (edge: null, unsupported: true);
  } on PlatformException {
    return (edge: null, unsupported: false);
  }
}

/// Tracks `FlutterView` physical geometry vs `viewInsets` with zero allocations so keyboard-only
/// `didChangeMetrics` ticks skip platform-channel queries while window-geometry changes re-query.
final class NvViewMetricsTracker {
  bool _seen = false;
  Size _size = Size.zero;
  double _dpr = 0;
  double _padL = 0, _padT = 0, _padR = 0, _padB = 0;
  double _insL = 0, _insT = 0, _insR = 0, _insB = 0;

  /// Records [view]'s metrics; returns `true` when platform-channel queries should re-run.
  bool shouldRequeryPlatformChannels(FlutterView? view) {
    if (view == null) return true;
    final sz = view.physicalSize, vp = view.viewPadding, vi = view.viewInsets;
    final dpr = view.devicePixelRatio;
    final geomChanged = !_seen ||
        sz != _size ||
        dpr != _dpr ||
        vp.left != _padL || vp.top != _padT || vp.right != _padR || vp.bottom != _padB;
    final insetsChanged = _seen &&
        (vi.left != _insL || vi.top != _insT || vi.right != _insR || vi.bottom != _insB);
    _seen = true;
    _size = sz;
    _dpr = dpr;
    _padL = vp.left; _padT = vp.top; _padR = vp.right; _padB = vp.bottom;
    _insL = vi.left; _insT = vi.top; _insR = vi.right; _insB = vi.bottom;
    return geomChanged || !insetsChanged;
  }

  /// Logical size of the physical display backing [view] (used for iPad Split View classification).
  static Size? physicalDisplayLogicalSize(FlutterView? view) {
    if (view == null) return null;
    final display = view.display, displayDpr = display.devicePixelRatio;
    if (display.size.isFinite && !display.size.isEmpty && displayDpr.isFinite && displayDpr > 0) {
      return Size(display.size.width / displayDpr, display.size.height / displayDpr);
    }
    final viewDpr = view.devicePixelRatio;
    if (view.physicalSize.isFinite && !view.physicalSize.isEmpty && viewDpr.isFinite && viewDpr > 0) {
      return Size(view.physicalSize.width / viewDpr, view.physicalSize.height / viewDpr);
    }
    return null;
  }

  /// Raw OS keyboard bottom inset (logical dp) from [view] when its height matches [mqHeight].
  static double viewKeyboardInsetBottom(FlutterView? view, double mqHeight) {
    if (view == null) return 0.0;
    final dpr = view.devicePixelRatio;
    if (!dpr.isFinite || dpr <= 0.0) return 0.0;
    final viewH = view.physicalSize.height / dpr;
    if (!viewH.isFinite || (viewH - mqHeight).abs() > 1.5) return 0.0;
    final kb = view.viewInsets.bottom / dpr;
    return kb.isFinite && kb > 0.0 ? kb : 0.0;
  }
}
