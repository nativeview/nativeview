/// Flutter [SplashPlatformAdapter] coordinating lifecycle state, live [RenderBox] geometry
/// metrics, and exit transitions with [NvSplashOverlay].
library;

import 'package:flutter/foundation.dart' show ChangeNotifier;
import 'package:nativeview_splash_dart/web.dart';

/// Callback invoked by [FlutterSplashAdapter] when a mounted [NvSplashOverlay] should start or
/// complete an exit transition. Returns `true` when an animation is running (`SplashState.hiding`)
/// or `false` when the transition settled immediately (`SplashState.hidden`).
typedef SplashOverlayHideCallback = bool Function(SplashExit exit);

/// Callback invoked by [FlutterSplashAdapter] to sample live layout metrics from a mounted
/// [NvSplashOverlay].
typedef SplashOverlayMetricsCallback = SplashMetrics Function();

/// Flutter [SplashPlatformAdapter] binding `DartSplashHost` to [NvSplashOverlay].
final class FlutterSplashAdapter extends ChangeNotifier implements SplashPlatformAdapter {
  FlutterSplashAdapter({
    bool initiallyVisible = true,
    SplashMetrics? fallbackMetrics,
  })  : _state = initiallyVisible ? SplashState.visible : SplashState.hidden,
        _fallbackMetrics = fallbackMetrics ?? emptySplashMetrics;

  SplashState _state;
  bool _autoHidePrevented = false;
  SplashExit? _lastExit;
  SplashMetrics _fallbackMetrics;

  SplashOverlayHideCallback? _onHide;
  SplashOverlayMetricsCallback? _onQueryMetrics;
  Object? _bindingToken;

  /// Whether [preventAutoHide] has been called on this adapter.
  bool get autoHidePrevented => _autoHidePrevented;

  /// Most recent validated [SplashExit] passed to [hide].
  SplashExit? get lastExit => _lastExit;

  /// Whether an [NvSplashOverlay] widget is currently attached to this adapter.
  bool get isAttached => _bindingToken != null;

  /// Attaches a mounted [NvSplashOverlay] widget state to this adapter.
  void attachOverlay({
    required Object token,
    required SplashOverlayHideCallback onHide,
    required SplashOverlayMetricsCallback onQueryMetrics,
  }) {
    _bindingToken = token;
    _onHide = onHide;
    _onQueryMetrics = onQueryMetrics;
  }

  /// Detaches a previously attached [NvSplashOverlay] widget state.
  void detachOverlay(Object token) {
    if (!identical(_bindingToken, token)) return;
    _bindingToken = null;
    _onHide = null;
    _onQueryMetrics = null;
  }

  /// Called by [NvSplashOverlay] after its first frame is painted.
  ///
  /// Dismisses immediately when `!holdManual && !autoHidePrevented && state == Visible`.
  bool handleFirstFrame({required bool holdManual}) {
    if (_state != SplashState.visible || holdManual || _autoHidePrevented) {
      return false;
    }
    _state = SplashState.hidden;
    notifyListeners();
    return true;
  }

  /// Marks an in-flight animated hide transition finished (`Hiding -> Hidden`).
  bool completeHide() {
    if (_state != SplashState.hiding) return false;
    _state = SplashState.hidden;
    notifyListeners();
    return true;
  }

  /// Updates the fallback metrics reported when no [NvSplashOverlay] is mounted.
  void setFallbackMetrics(SplashMetrics metrics) {
    SplashValidator.validateMetrics(metrics);
    _fallbackMetrics = metrics;
  }

  /// Resets the splash adapter back to [SplashState.visible] (useful for tests or hot restart).
  void reset({bool visible = true}) {
    _state = visible ? SplashState.visible : SplashState.hidden;
    _autoHidePrevented = false;
    _lastExit = null;
    notifyListeners();
  }

  @override
  void preventAutoHide() {
    if (!_autoHidePrevented) {
      _autoHidePrevented = true;
      notifyListeners();
    }
  }

  @override
  void hide(SplashExit exit) {
    SplashValidator.validateExit(exit);
    if (_state == SplashState.hidden || _state == SplashState.hiding) return;
    _lastExit = exit;

    final onHide = _onHide;
    if (onHide != null) {
      final animating = onHide(exit);
      final next = animating ? SplashState.hiding : SplashState.hidden;
      if (_state != next) {
        _state = next;
        notifyListeners();
      }
      return;
    }

    _state = SplashState.hidden;
    notifyListeners();
  }

  @override
  SplashState state() => _state;

  @override
  SplashMetrics metrics() {
    final sampled = _onQueryMetrics?.call() ?? _fallbackMetrics;
    final synchronized = SplashMetrics(
      visible: _state != SplashState.hidden,
      hasIconRect: sampled.hasIconRect,
      iconX: sampled.iconX,
      iconY: sampled.iconY,
      iconWidth: sampled.iconWidth,
      iconHeight: sampled.iconHeight,
      viewportWidth: sampled.viewportWidth,
      viewportHeight: sampled.viewportHeight,
    );
    SplashValidator.validateMetrics(synchronized);
    return synchronized;
  }
}
