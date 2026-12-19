/// Web-safe splash platform adapter contracts and deterministic in-memory adapter (zero `dart:ffi`).
library;

import 'package:nativeview_host/nativeview_host.dart' show NvServiceRegistry;

import 'nv_splash_policy.generated.dart';
import 'splash_hybrid_types.generated.dart';
import 'validation.dart';

/// Empty hidden [SplashMetrics] constant.
const SplashMetrics emptySplashMetrics = SplashMetrics(
  visible: false,
  hasIconRect: false,
  iconX: 0,
  iconY: 0,
  iconWidth: 0,
  iconHeight: 0,
  viewportWidth: 0,
  viewportHeight: 0,
);

/// Platform-neutral splash adapter implemented by Flutter widgets, web hosts, and test harnesses.
abstract interface class SplashPlatformAdapter {
  /// Instructs the host to hold the splash screen open until [hide] is called.
  void preventAutoHide();

  /// Dismisses the splash screen using a validated [SplashExit] transition.
  void hide(SplashExit exit);

  /// Queries the current [SplashState].
  SplashState state();

  /// Queries the current visibility, viewport dimensions, and optional icon bounding rectangle.
  SplashMetrics metrics();
}

/// Fallback adapter reporting an already-hidden splash screen while enforcing exit validation.
final class UnsupportedSplashAdapter implements SplashPlatformAdapter {
  const UnsupportedSplashAdapter();

  @override
  void preventAutoHide() {}

  @override
  void hide(SplashExit exit) {
    SplashValidator.validateExit(exit);
  }

  @override
  SplashState state() => SplashState.hidden;

  @override
  SplashMetrics metrics() => emptySplashMetrics;
}

/// Deterministic in-memory [SplashPlatformAdapter] for tests and headless runs.
///
/// Mirrors `nativeview_splash::MemorySplash`: starts in [SplashState.visible], tracks
/// `preventAutoHide()` and validated `hide()` calls, and supports optional [deferredSettling]
/// (`Visible -> Hiding` until [finishHide] is called).
final class InMemorySplashAdapter implements SplashPlatformAdapter {
  InMemorySplashAdapter({
    SplashMetrics? initialMetrics,
    this.holdManual = false,
    this.deferredSettling = false,
    this.reducedMotion = false,
  }) : _metrics = initialMetrics ??
            const SplashMetrics(
              visible: true,
              hasIconRect: false,
              iconX: 0,
              iconY: 0,
              iconWidth: 0,
              iconHeight: 0,
              viewportWidth: 0,
              viewportHeight: 0,
            );

  bool holdManual;
  bool deferredSettling;
  bool reducedMotion;

  SplashState _state = SplashState.visible;
  bool _autoHidePrevented = false;
  int _preventAutoHideCalls = 0;
  int _hideCalls = 0;
  SplashExit? _lastExit;
  final List<SplashExit> _exitHistory = <SplashExit>[];
  SplashMetrics _metrics;

  bool get autoHidePrevented => _autoHidePrevented;
  int get preventAutoHideCalls => _preventAutoHideCalls;
  int get hideCalls => _hideCalls;
  SplashExit? get lastExit => _lastExit;
  List<SplashExit> get exitHistory => List<SplashExit>.unmodifiable(_exitHistory);

  /// Updates the reported geometry metrics (`visible` is synchronized with [state] on read).
  void setMetrics(SplashMetrics metrics) {
    SplashValidator.validateMetrics(metrics);
    _metrics = metrics;
  }

  /// Simulates the first rendered application frame.
  ///
  /// Returns `true` if the splash automatically dismissed (`Visible -> Hidden`), or `false` if
  /// kept open by [holdManual], [preventAutoHide], or an already-hiding/hidden state.
  bool onFirstFrame() {
    if (_state != SplashState.visible || holdManual || _autoHidePrevented) {
      return false;
    }
    _state = SplashState.hidden;
    return true;
  }

  /// Settles an in-flight [SplashState.hiding] transition to [SplashState.hidden].
  ///
  /// Returns `true` iff this call transitioned `Hiding -> Hidden`.
  bool finishHide() {
    if (_state != SplashState.hiding) return false;
    _state = SplashState.hidden;
    return true;
  }

  /// Resets the adapter back to [SplashState.visible] and clears call counters.
  void reset() {
    _state = SplashState.visible;
    _autoHidePrevented = false;
    _preventAutoHideCalls = 0;
    _hideCalls = 0;
    _lastExit = null;
    _exitHistory.clear();
  }

  @override
  void preventAutoHide() {
    _autoHidePrevented = true;
    _preventAutoHideCalls += 1;
  }

  @override
  void hide(SplashExit exit) {
    SplashValidator.validateExit(exit);
    _hideCalls += 1;
    if (_state == SplashState.hidden || _state == SplashState.hiding) {
      return;
    }
    final effective = (reducedMotion && exit.kind == SplashExitKind.scaleFade)
        ? SplashExit(kind: SplashExitKind.fade, durationMs: exit.durationMs, scaleX1000: NvSplashPolicy.exitScaleIdentityX1000)
        : exit;
    _lastExit = effective;
    _exitHistory.add(effective);

    if (deferredSettling &&
        effective.kind != SplashExitKind.instant &&
        effective.durationMs > 0) {
      _state = SplashState.hiding;
    } else {
      _state = SplashState.hidden;
    }
  }

  @override
  SplashState state() => _state;

  @override
  SplashMetrics metrics() {
    final result = SplashMetrics(
      visible: _state != SplashState.hidden,
      hasIconRect: _metrics.hasIconRect,
      iconX: _metrics.iconX,
      iconY: _metrics.iconY,
      iconWidth: _metrics.iconWidth,
      iconHeight: _metrics.iconHeight,
      viewportWidth: _metrics.viewportWidth,
      viewportHeight: _metrics.viewportHeight,
    );
    SplashValidator.validateMetrics(result);
    return result;
  }
}

final class _AdapterLocalProvider implements SplashLocalProvider {
  _AdapterLocalProvider(this._adapter);
  final SplashPlatformAdapter _adapter;

  @override
  void preventAutoHide() => _adapter.preventAutoHide();

  @override
  void hideValue(SplashExit exit) {
    SplashValidator.validateExit(exit);
    _adapter.hide(exit);
  }

  @override
  SplashState state() => _adapter.state();

  @override
  SplashMetrics metrics() {
    final value = _adapter.metrics();
    SplashValidator.validateMetrics(value);
    return value;
  }
}

/// Adapts any pure-Dart/Flutter [SplashPlatformAdapter] into a zero-FFI [SplashClient].
extension SplashPlatformAdapterClientExt on SplashPlatformAdapter {
  /// Wraps this adapter as a [SplashLocalProvider] for `NvServiceRegistry` / in-process clients.
  SplashLocalProvider toLocalProvider() => _AdapterLocalProvider(this);

  /// Returns an in-process [SplashClient] backed by this adapter (web-safe, zero FFI hop).
  SplashClient toClient() => SplashClient.inProcess(_AdapterLocalProvider(this));

  /// Registers this adapter as the default in-process provider for `SplashClient()`.
  void registerDefault() {
    NvServiceRegistry.registerProvider(SplashDirectConstants.serviceId, _AdapterLocalProvider(this));
  }
}

/// Convenience exit helpers on the generated [SplashClient].
extension SplashClientConvenienceExt on SplashClient {
  void hideInstant() => hideValue(
        const SplashExit(
          kind: SplashExitKind.instant,
          durationMs: 0,
          scaleX1000: NvSplashPolicy.exitScaleIdentityX1000,
        ),
      );

  void hideFade({int? durationMs}) => hideValue(
        SplashExit(
          kind: SplashExitKind.fade,
          durationMs: durationMs ?? NvSplashPolicy.defaultExitDurationMs,
          scaleX1000: NvSplashPolicy.exitScaleIdentityX1000,
        ),
      );

  void hideScaleFade({int? durationMs, int? scaleX1000}) => hideValue(
        SplashExit(
          kind: SplashExitKind.scaleFade,
          durationMs: durationMs ?? NvSplashPolicy.defaultExitDurationMs,
          scaleX1000: scaleX1000 ?? NvSplashPolicy.defaultExitScaleX1000,
        ),
      );
}
