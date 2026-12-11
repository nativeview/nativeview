/// Direct-FFI Dart camera host (`HybridCameraHost`) forwarding control-plane operations to a
/// swappable [CameraPlatformAdapter] and pushing events through `NvDirectEventSink`.
library;

import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'camera_hybrid.generated.dart';
import 'platform_adapter.dart';

/// Optional test/host hook intercepting outgoing camera events before native emission.
typedef CameraEventTap = void Function(String eventName, int surfaceId, Map<String, Object?> fields);

/// Direct-FFI [HybridCameraHost] backed by a swappable [CameraPlatformAdapter].
final class DartCameraHost extends HybridCameraHost implements CameraEventCallbacks {
  DartCameraHost({CameraPlatformAdapter? adapter, this.eventTap})
      : _adapter = adapter ?? const UnsupportedCameraAdapter() {
    _adapter.attachEventCallbacks(this);
  }

  CameraPlatformAdapter _adapter;
  NvDirectEventSink? _eventSink;

  /// Optional observer invoked on every outgoing push event (useful in pure-Dart tests & Flutter).
  CameraEventTap? eventTap;

  CameraPlatformAdapter get adapter => _adapter;

  set adapter(CameraPlatformAdapter value) {
    if (identical(value, _adapter)) return;
    _adapter.attachEventCallbacks(null);
    _adapter = value;
    _adapter.attachEventCallbacks(this);
  }

  void attachEventSink(NvDirectEventSink sink) {
    _eventSink = sink;
  }

  void detachEventSink() {
    _eventSink = null;
  }

  @override
  CameraCapabilities capabilities(NvSurfaceToken surface) => _adapter.capabilities(surface);

  @override
  CameraPermissionState checkPermission(NvSurfaceToken surface, bool includeAudio) =>
      _adapter.checkPermission(surface, includeAudio);

  @override
  Future<CameraPermissionState> requestPermission(
    NvSurfaceToken surface,
    bool includeAudio, {
    int requestId = 0,
  }) =>
      _adapter.requestPermission(surface, includeAudio, requestId: requestId);

  @override
  List<CameraDeviceInfo> listDevices(NvSurfaceToken surface) => _adapter.listDevices(surface);

  @override
  List<CameraFormatInfo> listFormats(NvSurfaceToken surface, String deviceId) =>
      _adapter.listFormats(surface, deviceId);

  @override
  Future<int> openSession(NvSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) =>
      _adapter.openSession(surface, config, requestId: requestId);

  @override
  Future<void> configureSession(
    NvSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) =>
      _adapter.configureSession(surface, sessionId, config, requestId: requestId);

  @override
  void setActive(NvSurfaceToken surface, int sessionId, bool active) => _adapter.setActive(surface, sessionId, active);

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) => _adapter.closeSession(surface, sessionId);

  @override
  void setZoom(NvSurfaceToken surface, int sessionId, double zoom) => _adapter.setZoom(surface, sessionId, zoom);

  @override
  void setTorch(NvSurfaceToken surface, int sessionId, CameraTorchMode mode) =>
      _adapter.setTorch(surface, sessionId, mode);

  @override
  void focusPoint(NvSurfaceToken surface, int sessionId, double x, double y) =>
      _adapter.focusPoint(surface, sessionId, x, y);

  @override
  void setExposureBias(NvSurfaceToken surface, int sessionId, double ev) =>
      _adapter.setExposureBias(surface, sessionId, ev);

  @override
  void rampZoom(NvSurfaceToken surface, int sessionId, double zoom, double rate) =>
      _adapter.rampZoom(surface, sessionId, zoom, rate);

  @override
  void cancelZoomRamp(NvSurfaceToken surface, int sessionId) => _adapter.cancelZoomRamp(surface, sessionId);

  @override
  void setManualExposure(NvSurfaceToken surface, int sessionId, double iso, int durationNs) =>
      _adapter.setManualExposure(surface, sessionId, iso, durationNs);

  @override
  CameraVideoEffectsState getVideoEffects(NvSurfaceToken surface, int sessionId) => const CameraVideoEffectsState(
        centerStageSupported: false,
        centerStageEnabled: false,
        centerStageActive: false,
        portraitSupported: false,
        portraitEnabled: false,
        portraitActive: false,
        portraitAperture: 0.0,
        portraitApertureMin: 0.0,
        portraitApertureMax: 0.0,
        studioLightSupported: false,
        studioLightEnabled: false,
        studioLightActive: false,
        studioLightIntensity: 0.0,
        backgroundReplacementSupported: false,
        backgroundReplacementEnabled: false,
        backgroundReplacementActive: false,
        backgroundReplacementUrl: '',
        reactionsSupported: false,
        reactionsEnabled: false,
        reactionGesturesEnabled: false,
        canPerformReactions: false,
        canControlEffectsInApp: false,
        supportsSystemEffectsUi: false,
        availableReactions: <CameraReactionKind>[],
      );

  Never _unsupportedVideoEffects() =>
      throw DirectException(ModStatus.unsupported.code, 'video effects unsupported in Dart adapter');

  @override
  void setVideoEffectEnabled(
    NvSurfaceToken surface,
    int sessionId,
    CameraVideoEffectKind effect,
    bool enabled,
  ) =>
      _unsupportedVideoEffects();

  @override
  void setVideoEffectIntensity(
    NvSurfaceToken surface,
    int sessionId,
    CameraVideoEffectKind effect,
    double value,
  ) =>
      _unsupportedVideoEffects();

  @override
  void setBackgroundReplacementUrl(NvSurfaceToken surface, int sessionId, String url) =>
      _unsupportedVideoEffects();

  @override
  void performReaction(NvSurfaceToken surface, int sessionId, CameraReactionKind reaction) =>
      _unsupportedVideoEffects();

  @override
  void showSystemVideoEffectsUi(NvSurfaceToken surface) => _unsupportedVideoEffects();

  @override
  void setWhiteBalance(
    NvSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) =>
      _adapter.setWhiteBalance(surface, sessionId, mode, temperatureK, tint);

  @override
  void set3aLock(NvSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) =>
      _adapter.set3aLock(surface, sessionId, lockAf, lockAe, lockAwb);

  @override
  Future<CapturedPhoto> takePhoto(
    NvSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) =>
      _adapter.takePhoto(surface, sessionId, opts, requestId: requestId);

  @override
  Future<CapturedPhoto> takeSnapshot(
    NvSurfaceToken surface,
    int sessionId,
    SnapshotOptions opts, {
    int requestId = 0,
  }) =>
      _adapter.takeSnapshot(surface, sessionId, opts, requestId: requestId);

  @override
  Future<void> startRecording(
    NvSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) =>
      _adapter.startRecording(surface, sessionId, opts, requestId: requestId);

  @override
  void pauseRecording(NvSurfaceToken surface, int sessionId) => _adapter.pauseRecording(surface, sessionId);

  @override
  void resumeRecording(NvSurfaceToken surface, int sessionId) => _adapter.resumeRecording(surface, sessionId);

  @override
  Future<RecordedVideo> stopRecording(NvSurfaceToken surface, int sessionId, {int requestId = 0}) =>
      _adapter.stopRecording(surface, sessionId, requestId: requestId);

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) => _adapter.onSurfaceTeardown(surface);

  @override
  void cancel(int requestId) => _adapter.cancel(requestId);

  @override
  void emitDeviceListChanged() {
    eventTap?.call('device_list_changed', 0, const <String, Object?>{});
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraDeviceListChanged(sink, nvSurfaceToken(), const CameraDeviceListChangedEvent());
  }

  @override
  void emitSessionStateChanged(NvSurfaceToken target, int sessionId, CameraSessionState state) {
    eventTap?.call('session_state_changed', target.surfaceId, <String, Object?>{
      'sessionId': sessionId,
      'state': state,
    });
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraSessionStateChanged(
      sink,
      target,
      CameraSessionStateChangedEvent(sessionId: sessionId, state: state),
    );
  }

  @override
  void emitInterrupted(NvSurfaceToken target, int sessionId, CameraInterruptionReason reason) {
    eventTap?.call('interrupted', target.surfaceId, <String, Object?>{
      'sessionId': sessionId,
      'reason': reason,
    });
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraInterrupted(sink, target, CameraInterruptedEvent(sessionId: sessionId, reason: reason));
  }

  @override
  void emitThermalStateChanged(CameraThermalState state) {
    eventTap?.call('thermal_state_changed', 0, <String, Object?>{'state': state});
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraThermalStateChanged(sink, nvSurfaceToken(), CameraThermalStateChangedEvent(state: state));
  }

  @override
  void emitRecordingProgress(NvSurfaceToken target, int sessionId, int durationMs, int bytesWritten) {
    eventTap?.call('recording_progress', target.surfaceId, <String, Object?>{
      'sessionId': sessionId,
      'durationMs': durationMs,
      'bytesWritten': bytesWritten,
    });
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraRecordingProgress(
      sink,
      target,
      CameraRecordingProgressEvent(sessionId: sessionId, durationMs: durationMs, bytesWritten: bytesWritten),
    );
  }

  @override
  void emitError(NvSurfaceToken target, int sessionId, int code, String message) {
    eventTap?.call('error', target.surfaceId, <String, Object?>{
      'sessionId': sessionId,
      'code': code,
      'message': message,
    });
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraError(sink, target, CameraErrorEvent(sessionId: sessionId, code: code, message: message));
  }

  @override
  void emitBarcodeDetected(NvSurfaceToken target, BarcodeDetected barcode) {
    eventTap?.call('barcode_detected', target.surfaceId, <String, Object?>{
      'sessionId': barcode.sessionId,
      'format': barcode.format,
      'value': barcode.value,
      'x': barcode.x,
      'y': barcode.y,
      'width': barcode.width,
      'height': barcode.height,
    });
    final sink = _eventSink;
    if (sink == null || sink.emitFn == ffi.nullptr) return;
    emitCameraBarcodeDetected(sink, target, CameraBarcodeDetectedEvent(barcode: barcode));
  }
}
