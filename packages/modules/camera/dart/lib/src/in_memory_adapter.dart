/// Deterministic L4 in-memory [CameraPlatformAdapter] mirroring Rust `MemoryCameraBackend` for
/// headless hosts, unit tests, and widget tests.
library;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'camera_hybrid_types.generated.dart';
import 'platform_adapter.dart';
import 'policy.dart';

/// Read-only snapshot of an open [InMemoryCameraAdapter] session.
final class InMemoryCameraSession implements SurfaceOwnedSession {
  InMemoryCameraSession({
    required this.sessionId,
    required this.ownerSurfaceId,
    required this.ownerReloadGen,
    required this.deviceId,
    required this.formatId,
    required this.state,
    required this.active,
    required this.enableHdr,
    required this.enableMultiCam,
    required this.zoom,
    required this.torch,
    required this.exposureBias,
    required this.width,
    required this.height,
    required this.photoWidth,
    required this.photoHeight,
    required this.photoQualityPrioritization,
    this.maxPhotoDimensions,
    this.barcodeScan = const BarcodeScanConfig(enabled: false, formats: <BarcodeFormat>[], throttleMs: 0),
  });

  final int sessionId;
  @override
  final int ownerSurfaceId;
  @override
  final int ownerReloadGen;
  String deviceId;
  int formatId;
  CameraSessionState state;
  bool active;
  bool enableHdr;
  bool enableMultiCam;
  double zoom;
  double? zoomRampRate;
  CameraTorchMode torch;
  double exposureBias;
  double? manualIso;
  int? manualExposureDurationNs;
  CameraWhiteBalanceMode whiteBalanceMode = CameraWhiteBalanceMode.auto;
  double whiteBalanceTemperatureK = 5500.0;
  double whiteBalanceTint = 0.0;
  bool lockAf = false;
  bool lockAe = false;
  bool lockAwb = false;
  (double, double)? lastFocusPoint;
  String? recordingPath;
  bool recordingPaused = false;
  bool recordingAudio = false;
  int width;
  int height;
  int photoWidth;
  int photoHeight;
  CameraPhotoQualityPrioritization photoQualityPrioritization;
  CameraDimensions? maxPhotoDimensions;
  BarcodeScanConfig barcodeScan;

  NvSurfaceToken get ownerToken => nvSurfaceToken(surfaceId: ownerSurfaceId, reloadGen: ownerReloadGen);
}

/// Full L4 in-memory [CameraPlatformAdapter] with realistic back/front virtual devices, all 5 L4
/// manual/ramp controls, `RAW+JPEG` photo capture, `CameraErrorCode.diskFull`, and `surface_scoped`
/// session cleanup.
final class InMemoryCameraAdapter implements CameraPlatformAdapter {
  InMemoryCameraAdapter({
    this.cameraPermission = CameraPermissionState.granted,
    this.audioPermission = CameraPermissionState.granted,
    this.availableDiskBytes = CameraPolicyHelpers.minStartDiskBytes * 8,
  });

  CameraPermissionState cameraPermission;
  CameraPermissionState audioPermission;
  int availableDiskBytes;

  CameraEventCallbacks? _events;
  final Map<int, InMemoryCameraSession> _sessions = <int, InMemoryCameraSession>{};
  int _nextSessionId = 1;
  int _photoSeq = 0;

  static const CameraCapabilities _caps = CameraCapabilities(
    hasCamera: true,
    supportsPhoto: true,
    supportsVideoRecording: true,
    supportsTorch: true,
    supportsMultiCam: true,
    supportsHdr: true,
    supportsRaw: true,
    maxConcurrentSessions: 2,
  );

  static const List<CameraDeviceInfo> _devices = <CameraDeviceInfo>[
    CameraDeviceInfo(
      id: 'mem-back-wide',
      name: 'Memory Back Wide',
      position: CameraPosition.back,
      lensKind: CameraLensKind.wide,
      hasFlash: true,
      hasTorch: true,
      isMultiCam: true,
      minZoom: 0.5,
      maxZoom: 10.0,
      neutralZoom: 1.0,
      minExposureBias: -4.0,
      maxExposureBias: 4.0,
      sensorOrientationDeg: 90,
      minIso: 50.0,
      maxIso: 3200.0,
      minExposureDurationNs: 100000,
      maxExposureDurationNs: 1000000000,
      supportsManual3a: true,
      supportsWbGains: true,
      supportsRaw: true,
      virtualSwitchOverZoomFactors: <double>[2.0, 5.0],
    ),
    CameraDeviceInfo(
      id: 'mem-front-truedepth',
      name: 'Memory Front TrueDepth',
      position: CameraPosition.front,
      lensKind: CameraLensKind.trueDepth,
      hasFlash: false,
      hasTorch: false,
      isMultiCam: false,
      minZoom: 1.0,
      maxZoom: 3.0,
      neutralZoom: 1.0,
      minExposureBias: -2.0,
      maxExposureBias: 2.0,
      sensorOrientationDeg: 270,
      minIso: 50.0,
      maxIso: 1600.0,
      minExposureDurationNs: 100000,
      maxExposureDurationNs: 500000000,
      supportsManual3a: true,
      supportsWbGains: true,
      supportsRaw: false,
      virtualSwitchOverZoomFactors: <double>[],
    ),
  ];

  static const Map<String, List<CameraFormatInfo>> _formats = <String, List<CameraFormatInfo>>{
    'mem-back-wide': <CameraFormatInfo>[
      CameraFormatInfo(
        formatId: 1,
        photoWidth: 4032,
        photoHeight: 3024,
        supportedPhotoDimensions: <CameraDimensions>[
          CameraDimensions(width: 1920, height: 1080),
          CameraDimensions(width: 3024, height: 2268),
          CameraDimensions(width: 4032, height: 3024),
        ],
        videoWidth: 1920,
        videoHeight: 1080,
        minFps: 15.0,
        maxFps: 60.0,
        supportsVideoHdr: true,
        supportsPhotoHdr: true,
        supportsLowLightBoost: true,
        pixelFormat: CameraPixelFormatKind.nv12,
        supportedStabilization: <CameraStabilizationMode>[
          CameraStabilizationMode.off,
          CameraStabilizationMode.standard,
          CameraStabilizationMode.cinematic,
        ],
      ),
      CameraFormatInfo(
        formatId: 2,
        photoWidth: 4032,
        photoHeight: 3024,
        supportedPhotoDimensions: <CameraDimensions>[
          CameraDimensions(width: 1920, height: 1080),
          CameraDimensions(width: 3840, height: 2160),
          CameraDimensions(width: 4032, height: 3024),
        ],
        videoWidth: 3840,
        videoHeight: 2160,
        minFps: 24.0,
        maxFps: 60.0,
        supportsVideoHdr: true,
        supportsPhotoHdr: true,
        supportsLowLightBoost: false,
        pixelFormat: CameraPixelFormatKind.p010,
        supportedStabilization: <CameraStabilizationMode>[
          CameraStabilizationMode.off,
          CameraStabilizationMode.standard,
        ],
      ),
    ],
    'mem-front-truedepth': <CameraFormatInfo>[
      CameraFormatInfo(
        formatId: 10,
        photoWidth: 3088,
        photoHeight: 2316,
        supportedPhotoDimensions: <CameraDimensions>[
          CameraDimensions(width: 1920, height: 1080),
          CameraDimensions(width: 3088, height: 2316),
        ],
        videoWidth: 1920,
        videoHeight: 1080,
        minFps: 15.0,
        maxFps: 60.0,
        supportsVideoHdr: false,
        supportsPhotoHdr: true,
        supportsLowLightBoost: false,
        pixelFormat: CameraPixelFormatKind.nv12,
        supportedStabilization: <CameraStabilizationMode>[
          CameraStabilizationMode.off,
          CameraStabilizationMode.standard,
        ],
      ),
    ],
  };

  InMemoryCameraSession? session(int sessionId) => _sessions[sessionId];
  int get sessionCount => _sessions.length;
  void emitBarcodeDetected(BarcodeDetected barcode) {
    final sess = _sessions[barcode.sessionId];
    if (sess == null) throw DirectException(ModStatus.notFound.code, 'session ${barcode.sessionId} not found');
    _events?.emitBarcodeDetected(sess.ownerToken, barcode);
  }

  @override
  void attachEventCallbacks(CameraEventCallbacks? callbacks) {
    _events = callbacks;
  }

  @override
  CameraCapabilities capabilities(NvSurfaceToken surface) => _caps;

  @override
  CameraPermissionState checkPermission(NvSurfaceToken surface, bool includeAudio) {
    if (includeAudio && audioPermission != CameraPermissionState.granted) return audioPermission;
    return cameraPermission;
  }

  @override
  Future<CameraPermissionState> requestPermission(
    NvSurfaceToken surface,
    bool includeAudio, {
    int requestId = 0,
  }) async {
    if (cameraPermission == CameraPermissionState.notDetermined) {
      cameraPermission = CameraPermissionState.granted;
    }
    if (includeAudio && audioPermission == CameraPermissionState.notDetermined) {
      audioPermission = CameraPermissionState.granted;
    }
    return checkPermission(surface, includeAudio);
  }

  @override
  List<CameraDeviceInfo> listDevices(NvSurfaceToken surface) => List<CameraDeviceInfo>.unmodifiable(_devices);

  @override
  List<CameraFormatInfo> listFormats(NvSurfaceToken surface, String deviceId) {
    final fmts = _formats[deviceId];
    if (fmts == null) throw DirectException(ModStatus.notFound.code, 'device $deviceId not found');
    return List<CameraFormatInfo>.unmodifiable(fmts);
  }

  @override
  Future<int> openSession(NvSurfaceToken surface, CameraSessionConfig config, {int requestId = 0}) async {
    CameraPolicyHelpers.validateSessionConfig(config);
    if (cameraPermission != CameraPermissionState.granted) {
      throw DirectException(ModStatus.permissionDenied.code, 'camera permission not granted');
    }
    if (config.enableAudio && audioPermission != CameraPermissionState.granted) {
      throw DirectException(ModStatus.permissionDenied.code, 'audio permission not granted');
    }
    if (_sessions.length >= _caps.maxConcurrentSessions) {
      throw DirectException(ModStatus.invalidArg.code, 'max concurrent sessions reached');
    }
    final dev = _selectDevice(config);
    final fmt = _selectFormat(dev.id, config);
    final photoDims = CameraPolicyHelpers.resolveMaxPhotoDimensions(fmt, config.maxPhotoDimensions, config.constraints);
    final id = _nextSessionId++;
    final state = config.active ? CameraSessionState.active : CameraSessionState.ready;
    final sess = InMemoryCameraSession(
      sessionId: id,
      ownerSurfaceId: surface.surfaceId,
      ownerReloadGen: surface.reloadGen,
      deviceId: dev.id,
      formatId: fmt.formatId,
      state: state,
      active: config.active,
      enableHdr: config.enableHdr && fmt.supportsVideoHdr,
      enableMultiCam: config.enableMultiCam && _caps.supportsMultiCam,
      zoom: CameraPolicyHelpers.clampZoom(config.zoom, dev),
      torch: dev.hasTorch ? config.torch : CameraTorchMode.off,
      exposureBias: 0.0,
      width: fmt.videoWidth,
      height: fmt.videoHeight,
      photoWidth: photoDims.width,
      photoHeight: photoDims.height,
      photoQualityPrioritization: config.photoQualityPrioritization,
      maxPhotoDimensions: config.maxPhotoDimensions,
      barcodeScan: config.barcodeScan,
    );
    _sessions[id] = sess;
    _events?.emitSessionStateChanged(sess.ownerToken, id, state);
    return id;
  }

  @override
  Future<void> configureSession(
    NvSurfaceToken surface,
    int sessionId,
    CameraSessionConfig config, {
    int requestId = 0,
  }) async {
    CameraPolicyHelpers.validateSessionConfig(config);
    final sess = _requireSession(surface, sessionId);
    if (sess.recordingPath != null) {
      throw DirectException(ModStatus.invalidArg.code, 'cannot reconfigure while recording');
    }
    final dev = _selectDevice(config);
    final fmt = _selectFormat(dev.id, config);
    final photoDims = CameraPolicyHelpers.resolveMaxPhotoDimensions(fmt, config.maxPhotoDimensions, config.constraints);
    sess
      ..deviceId = dev.id
      ..formatId = fmt.formatId
      ..active = config.active
      ..state = config.active ? CameraSessionState.active : CameraSessionState.ready
      ..enableHdr = config.enableHdr && fmt.supportsVideoHdr
      ..enableMultiCam = config.enableMultiCam && _caps.supportsMultiCam
      ..zoom = CameraPolicyHelpers.clampZoom(config.zoom, dev)
      ..zoomRampRate = null
      ..torch = dev.hasTorch ? config.torch : CameraTorchMode.off
      ..exposureBias = CameraPolicyHelpers.clampExposureBias(sess.exposureBias, dev)
      ..width = fmt.videoWidth
      ..height = fmt.videoHeight
      ..photoWidth = photoDims.width
      ..photoHeight = photoDims.height
      ..photoQualityPrioritization = config.photoQualityPrioritization
      ..maxPhotoDimensions = config.maxPhotoDimensions
      ..barcodeScan = config.barcodeScan;
  }

  @override
  void setActive(NvSurfaceToken surface, int sessionId, bool active) {
    final sess = _requireSession(surface, sessionId);
    sess.active = active;
    sess.state = active ? CameraSessionState.active : CameraSessionState.ready;
    _events?.emitSessionStateChanged(sess.ownerToken, sessionId, sess.state);
  }

  @override
  void closeSession(NvSurfaceToken surface, int sessionId) {
    final removed = _requireSession(surface, sessionId);
    _sessions.remove(sessionId);
    removed.state = CameraSessionState.closed;
    _events?.emitSessionStateChanged(removed.ownerToken, sessionId, CameraSessionState.closed);
  }

  @override
  void setZoom(NvSurfaceToken surface, int sessionId, double zoom) {
    if (!zoom.isFinite || zoom <= 0) {
      throw DirectException(ModStatus.invalidArg.code, 'zoom must be finite and > 0');
    }
    final sess = _requireSession(surface, sessionId);
    sess.zoom = CameraPolicyHelpers.clampZoom(zoom, _deviceOf(sess));
    sess.zoomRampRate = null;
  }

  @override
  void setTorch(NvSurfaceToken surface, int sessionId, CameraTorchMode mode) {
    final sess = _requireSession(surface, sessionId);
    final dev = _deviceOf(sess);
    if (mode != CameraTorchMode.off && !dev.hasTorch) {
      throw DirectException(ModStatus.unsupported.code, 'device has no torch');
    }
    sess.torch = mode;
  }

  @override
  void focusPoint(NvSurfaceToken surface, int sessionId, double x, double y) {
    if (!x.isFinite || !y.isFinite || x < 0 || x > 1 || y < 0 || y > 1) {
      throw DirectException(ModStatus.invalidArg.code, 'focus point out of [0, 1]');
    }
    _requireSession(surface, sessionId).lastFocusPoint = (x, y);
  }

  @override
  void setExposureBias(NvSurfaceToken surface, int sessionId, double ev) {
    if (!ev.isFinite) throw DirectException(ModStatus.invalidArg.code, 'exposure bias must be finite');
    final sess = _requireSession(surface, sessionId);
    sess.exposureBias = CameraPolicyHelpers.clampExposureBias(ev, _deviceOf(sess));
  }

  @override
  void rampZoom(NvSurfaceToken surface, int sessionId, double zoom, double rate) {
    final sess = _requireSession(surface, sessionId);
    final clamped = CameraPolicyHelpers.validateAndClampZoomRamp(zoom, rate, _deviceOf(sess));
    sess.zoom = clamped.zoom;
    sess.zoomRampRate = clamped.rate;
  }

  @override
  void cancelZoomRamp(NvSurfaceToken surface, int sessionId) {
    _requireSession(surface, sessionId).zoomRampRate = null;
  }

  @override
  void setManualExposure(NvSurfaceToken surface, int sessionId, double iso, int durationNs) {
    final sess = _requireSession(surface, sessionId);
    final clamped = CameraPolicyHelpers.validateAndClampManualExposure(iso, durationNs, _deviceOf(sess));
    sess.manualIso = clamped.iso;
    sess.manualExposureDurationNs = clamped.durationNs;
    sess.lockAe = true;
  }

  @override
  void setWhiteBalance(
    NvSurfaceToken surface,
    int sessionId,
    CameraWhiteBalanceMode mode,
    double temperatureK,
    double tint,
  ) {
    final sess = _requireSession(surface, sessionId);
    final clamped = CameraPolicyHelpers.validateAndClampWhiteBalance(mode, temperatureK, tint, _deviceOf(sess));
    sess.whiteBalanceMode = clamped.mode;
    if (clamped.mode == CameraWhiteBalanceMode.manual) {
      sess.whiteBalanceTemperatureK = clamped.temperatureK;
      sess.whiteBalanceTint = clamped.tint;
    }
    sess.lockAwb = clamped.mode != CameraWhiteBalanceMode.auto;
  }

  @override
  void set3aLock(NvSurfaceToken surface, int sessionId, bool lockAf, bool lockAe, bool lockAwb) {
    final sess = _requireSession(surface, sessionId);
    sess.lockAf = lockAf;
    sess.lockAe = lockAe;
    if (!lockAe) {
      sess.manualIso = null;
      sess.manualExposureDurationNs = null;
    }
    sess.lockAwb = lockAwb;
    if (!lockAwb) {
      sess.whiteBalanceMode = CameraWhiteBalanceMode.auto;
    }
  }

  @override
  Future<CapturedPhoto> takePhoto(
    NvSurfaceToken surface,
    int sessionId,
    PhotoCaptureOptions opts, {
    int requestId = 0,
  }) async {
    if (opts.quality < 0 || opts.quality > 100) {
      throw DirectException(ModStatus.invalidArg.code, 'photo quality must be 0..=100');
    }
    final sess = _requireSession(surface, sessionId);
    final dev = _deviceOf(sess);
    final wantsRaw = opts.format == PhotoCaptureFormat.rawDng ||
        opts.format == PhotoCaptureFormat.appleProRaw ||
        opts.format == PhotoCaptureFormat.rawPlusJpeg;
    if (wantsRaw && !dev.supportsRaw) {
      throw DirectException(ModStatus.unsupported.code, 'RAW capture unsupported on ${dev.id}');
    }
    _photoSeq++;
    final paths = CameraPolicyHelpers.resolvePhotoPaths(opts.format, opts.outputPath, _photoSeq);
    final iso = sess.manualIso ?? 100.0;
    final durNs = sess.manualExposureDurationNs ?? 8333333;
    return CapturedPhoto(
      filePath: paths.primaryPath,
      width: sess.photoWidth,
      height: sess.photoHeight,
      orientationDeg: 0,
      isMirrored: dev.position == CameraPosition.front,
      timestampNs: _photoSeq * 1000000,
      rawFilePath: paths.rawPath,
      iso: opts.preserveExif ? iso : 0.0,
      exposureDurationNs: opts.preserveExif ? durNs : 0,
      apertureFNumber: opts.preserveExif ? 1.8 : 0.0,
      focalLengthMm: opts.preserveExif ? 26.0 : 0.0,
    );
  }

  @override
  Future<CapturedPhoto> takeSnapshot(
    NvSurfaceToken surface,
    int sessionId,
    SnapshotOptions opts, {
    int requestId = 0,
  }) async {
    final sess = _requireSession(surface, sessionId);
    if (!sess.active) {
      throw DirectException(ModStatus.invalidArg.code, 'camera session $sessionId is not active');
    }
    if (opts.format != PhotoCaptureFormat.jpeg && opts.format != PhotoCaptureFormat.heif) {
      throw DirectException(ModStatus.unsupported.code, 'RAW snapshot is unsupported');
    }
    CameraPolicyHelpers.normalizeSnapshotQuality(opts.quality);
    final dev = _deviceOf(sess);
    _photoSeq++;
    final ext = opts.format == PhotoCaptureFormat.heif ? 'heic' : 'jpg';
    final path = (opts.outputPath != null && opts.outputPath!.isNotEmpty)
        ? opts.outputPath!
        : '/tmp/nv_camera_snapshot_$_photoSeq.$ext';
    return CapturedPhoto(
      filePath: path,
      width: sess.width,
      height: sess.height,
      orientationDeg: dev.sensorOrientationDeg,
      isMirrored: dev.position == CameraPosition.front,
      timestampNs: _photoSeq * 1000000,
      rawFilePath: null,
      iso: 0.0,
      exposureDurationNs: 0,
      apertureFNumber: 0.0,
      focalLengthMm: 0.0,
    );
  }

  @override
  Future<void> startRecording(
    NvSurfaceToken surface,
    int sessionId,
    RecordingOptions opts, {
    int requestId = 0,
  }) async {
    if (opts.outputPath.isEmpty) {
      throw DirectException(ModStatus.invalidArg.code, 'recording outputPath is empty');
    }
    final sess = _requireSession(surface, sessionId);
    if (!CameraPolicyHelpers.hasDiskSpaceToStart(availableDiskBytes)) {
      _events?.emitError(
        sess.ownerToken,
        sessionId,
        CameraErrorCode.diskFull.rawValue,
        'insufficient disk space to start recording',
      );
      throw DirectException(ModStatus.ioError.code, 'disk full');
    }
    if (sess.recordingPath != null) {
      throw DirectException(ModStatus.invalidArg.code, 'recording already active');
    }
    sess.recordingPath = opts.outputPath;
    sess.recordingPaused = false;
    sess.recordingAudio = opts.enableAudio;
  }

  /// Simulates one active recording progress tick, enforcing [CameraPolicyHelpers.shouldStopForLowDisk].
  bool tickRecordingProgress(int sessionId, int durationMs, int bytesWritten) {
    final sess = _sessions[sessionId];
    if (sess == null) throw DirectException(ModStatus.notFound.code, 'session $sessionId not found');
    if (sess.recordingPath == null) return false;
    _events?.emitRecordingProgress(sess.ownerToken, sessionId, durationMs, bytesWritten);
    if (CameraPolicyHelpers.shouldStopForLowDisk(availableDiskBytes)) {
      sess.recordingPath = null;
      sess.recordingPaused = false;
      _events?.emitError(
        sess.ownerToken,
        sessionId,
        CameraErrorCode.diskFull.rawValue,
        'recording auto-stopped due to low disk space',
      );
      return false;
    }
    return true;
  }

  @override
  void pauseRecording(NvSurfaceToken surface, int sessionId) {
    final sess = _requireSession(surface, sessionId);
    if (sess.recordingPath == null) throw DirectException(ModStatus.invalidArg.code, 'no active recording');
    sess.recordingPaused = true;
  }

  @override
  void resumeRecording(NvSurfaceToken surface, int sessionId) {
    final sess = _requireSession(surface, sessionId);
    if (sess.recordingPath == null) throw DirectException(ModStatus.invalidArg.code, 'no active recording');
    sess.recordingPaused = false;
  }

  @override
  Future<RecordedVideo> stopRecording(NvSurfaceToken surface, int sessionId, {int requestId = 0}) async {
    final sess = _requireSession(surface, sessionId);
    final path = sess.recordingPath;
    if (path == null) throw DirectException(ModStatus.invalidArg.code, 'no active recording');
    sess.recordingPath = null;
    sess.recordingPaused = false;
    return RecordedVideo(
      filePath: path,
      durationMs: 1000,
      bytesWritten: 65536,
      width: sess.width,
      height: sess.height,
      hasAudio: sess.recordingAudio,
    );
  }

  @override
  void onSurfaceTeardown(NvSurfaceToken surface) {
    if (surface.surfaceId == 0) return;
    final toClose = _sessions.values
        .where((s) => s.ownerSurfaceId == surface.surfaceId && s.ownerReloadGen == surface.reloadGen)
        .toList(growable: false);
    for (final s in toClose) {
      _sessions.remove(s.sessionId);
      s.state = CameraSessionState.closed;
      _events?.emitSessionStateChanged(surface, s.sessionId, CameraSessionState.closed);
    }
  }

  @override
  void cancel(int requestId) {}

  InMemoryCameraSession _requireSession(NvSurfaceToken surface, int sessionId) =>
      requireSurfaceOwnedSession(_sessions, surface, sessionId);

  CameraDeviceInfo _deviceOf(InMemoryCameraSession sess) =>
      _devices.firstWhere((d) => d.id == sess.deviceId, orElse: () => _devices.first);

  CameraDeviceInfo _selectDevice(CameraSessionConfig cfg) {
    if (cfg.deviceId.isNotEmpty) {
      for (final d in _devices) {
        if (d.id == cfg.deviceId) return d;
      }
    }
    for (final d in _devices) {
      if (d.position == cfg.position && d.lensKind == cfg.lensKind) return d;
    }
    for (final d in _devices) {
      if (d.position == cfg.position) return d;
    }
    return _devices.first;
  }

  CameraFormatInfo _selectFormat(String deviceId, CameraSessionConfig cfg) =>
      CameraPolicyHelpers.selectBestFormat(_formats[deviceId]!, cfg);
}
