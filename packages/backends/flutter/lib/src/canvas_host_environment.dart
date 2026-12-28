part of 'canvas_controller.dart';

const int _nvKeyboardInsetAllFlags =
    nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagInteractiveDismiss | nvKeyboardInsetFlagOsAdjustsResize;

/// Resolves surface-local keyboard occlusion height and `NV_KEYBOARD_INSET_FLAG_*` bitmask from
/// post-layout [surface], current [mq], and raw OS [viewInsetBottom] (`FlutterView.viewInsets`).
({double height, int flags}) resolveFlutterKeyboardInsets({
  required double mqViewInsetBottom,
  required double viewInsetBottom,
  required double windowHeight,
  required Rect surface,
}) {
  final mqKb = mqViewInsetBottom.isFinite && mqViewInsetBottom > 0.0 ? mqViewInsetBottom : 0.0;
  final viewKb = viewInsetBottom.isFinite && viewInsetBottom > 0.0 ? viewInsetBottom : 0.0;
  final kb = mqKb > 0.0 ? mqKb : viewKb;
  if (kb <= 0.0) return (height: 0.0, flags: 0);
  if (!windowHeight.isFinite || windowHeight <= 0.0) {
    final clamped = surface.height.isFinite && surface.height > 0.0 && kb > surface.height ? surface.height : kb;
    return (height: clamped, flags: nvKeyboardInsetFlagVisible);
  }
  final kbTop = windowHeight - kb;
  if (surface.bottom > kbTop + 0.5) {
    final rawOverlap = surface.bottom - kbTop;
    final clamped = rawOverlap > surface.height ? surface.height : rawOverlap;
    return clamped > 0.0 ? (height: clamped, flags: nvKeyboardInsetFlagVisible) : (height: 0.0, flags: 0);
  }
  if ((kbTop - surface.bottom).abs() <= 1.5) {
    return (height: kb, flags: nvKeyboardInsetFlagVisible | nvKeyboardInsetFlagOsAdjustsResize);
  }
  return (height: 0.0, flags: 0);
}

/// Host environment state of one real [NvCanvasController] (absent on `implements` test doubles
/// unless attached via [NvCanvasHostEnvironment.attachHostEventSinkForTesting]).
final class _HostEnvironment {
  _HostEnvironment({this.pushSink});

  /// Optional sink for unit/widget tests without a native `RuntimeSession`.
  final void Function(int serviceId, int eventId, Uint8List payload)? pushSink;
  /// Table keys last pushed to the runtime (`null` before the first successful push).
  List<Key64>? reported;
  /// Last pushed safe-area insets `(top, right, bottom, left)`.
  (double, double, double, double)? lastSafeArea;
  /// Last pushed display cutout wire payload.
  Uint8List? lastCutout;
  /// Last pushed display corner radii.
  NvDisplayCornerRadiiData? lastDisplayCorners;
  /// Reusable 8-byte little-endian `NvKeyboardInsets` buffer (0 steady-state allocs).
  final Uint8List keyboardBuf = Uint8List(nvWindowKeyboardInsetsBytes);
  late final ByteData keyboardView = ByteData.view(keyboardBuf.buffer);
  /// Last pushed keyboard insets primitives (NaN / -1 before first push; zero record boxing).
  double lastKeyboardHeight = double.nan;
  int lastKeyboardDurationMs = -1;
  int lastKeyboardFlags = -1;
  /// Set once a view reported its leaves through [NvCanvasHostEnvironment.reportHostLeaves].
  bool viewReported = false;
  /// Set while an attached app waits for a view's leaf report before its first scheduled tick.
  bool awaitingLeaves = false;
}

final Expando<_HostEnvironment> _hostEnvironment = Expando<_HostEnvironment>('nvHostEnvironment');

/// Host environment report of [NvCanvasController] (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`).
extension NvCanvasHostEnvironment on NvCanvasController {
  /// Attaches a recording host-event sink for widget tests using a mock [NvCanvasController].
  @visibleForTesting
  void attachHostEventSinkForTesting(void Function(int serviceId, int eventId, Uint8List payload) sink) {
    _hostEnvironment[this] = _HostEnvironment(pushSink: sink);
  }

  void _emitWindowEvent(_HostEnvironment env, int eventId, Uint8List payload) {
    if (env.pushSink case final sink?) {
      sink(nvServiceWindow, eventId, payload);
    } else {
      session.pushHostEvent(nvServiceWindow, eventId, payload);
    }
  }

  /// Table keys last reported, in registration order without duplicates.
  List<Key64> get reportedHostTables => _hostEnvironment[this]?.reported ?? const <Key64>[];

  /// Tells the runtime this host renders with Flutter (`nvHostToolkitFlutter`) and realizes the
  /// table of every leaf in [leaves]; controls with a native leaf choose it only for those tables.
  /// The runtime replays the latest report to every app it attaches; an unchanged set is not
  /// re-sent. [NvCanvasView] calls this with its painters, layer painters and overlays when it
  /// mounts and whenever they change.
  ///
  /// Controls choose their native or drawn leaf when they mount, so an app attached before any
  /// view reported renders its first scheduled frame only after this call (an explicit
  /// [NvCanvasController.tick] still renders at once).
  void reportHostLeaves(Iterable<NvTableLeaf> leaves) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    _pushHostLeaves(env, leaves);
    env.viewReported = true;
    if (env.awaitingLeaves) {
      env.awaitingLeaves = false;
      scheduleTick();
    }
  }

  /// Session start: reports the toolkit and the leaves the controller is created with.
  void _startHostEnvironment(Iterable<NvTableLeaf> leaves) =>
      _pushHostLeaves(_hostEnvironment[this] = _HostEnvironment(), leaves);

  void _pushHostLeaves(_HostEnvironment env, Iterable<NvTableLeaf> leaves) {
    final keys = <Key64>{for (final leaf in leaves) leaf.tableKey}.toList(growable: false);
    if (env.reported case final previous? when listEquals(previous, keys)) return;
    try {
      if (env.pushSink case final sink?) {
        sink(nvServiceWindow, nvEventWindowHostEnvironment, encodeHostEnvironment(nvHostToolkitFlutter, keys));
      } else {
        session.pushHostEnvironment(nvHostToolkitFlutter, keys);
      }
      env.reported = keys;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Whether scheduled ticks wait for a view's leaf report (see [reportHostLeaves]).
  bool get _awaitingHostLeaves => _hostEnvironment[this]?.awaitingLeaves ?? false;

  /// Last display corner radii pushed to the runtime (for diagnostics and tests).
  NvDisplayCornerRadiiData? get reportedDisplayCorners => _hostEnvironment[this]?.lastDisplayCorners;

  /// Last keyboard insets `(height, flags)` pushed to the runtime (for diagnostics and tests).
  ({double height, int flags})? get reportedKeyboardInsets {
    final env = _hostEnvironment[this];
    if (env == null || env.lastKeyboardFlags < 0) return null;
    return (height: env.lastKeyboardHeight, flags: env.lastKeyboardFlags);
  }

  /// Last display-cutout wire report pushed to the runtime (for diagnostics and tests).
  Uint8List? get reportedDisplayCutoutReport => _hostEnvironment[this]?.lastCutout;

  /// Pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (8B LE, zero steady-state allocations).
  void reportKeyboardInsets({required double height, int animationDurationMs = 0, int? flags}) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    final cleanH = height.isFinite && height > 0.0 ? height : 0.0;
    final dur = animationDurationMs <= 0 ? 0 : (animationDurationMs > 0xFFFF ? 0xFFFF : animationDurationMs);
    var cleanFlags = (flags ?? (cleanH > 0.0 ? nvKeyboardInsetFlagVisible : 0)) & _nvKeyboardInsetAllFlags;
    if (cleanH <= 0.0) cleanFlags &= ~nvKeyboardInsetFlagVisible;
    env.keyboardView.setFloat32(NvKeyboardInsetsLayout.height, cleanH, Endian.little);
    final wireH = env.keyboardView.getFloat32(NvKeyboardInsetsLayout.height, Endian.little);
    if (env.lastKeyboardFlags == cleanFlags &&
        env.lastKeyboardDurationMs == dur &&
        env.lastKeyboardHeight == wireH) {
      return;
    }
    env.keyboardView
      ..setUint16(NvKeyboardInsetsLayout.animationDurationMs, dur, Endian.little)
      ..setUint16(NvKeyboardInsetsLayout.flags, cleanFlags, Endian.little);
    try {
      _emitWindowEvent(env, nvEventWindowKeyboardInsets, env.keyboardBuf);
      env.lastKeyboardHeight = wireH;
      env.lastKeyboardDurationMs = dur;
      env.lastKeyboardFlags = cleanFlags;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Pushes deduplicated `NV_EVENT_WINDOW_DISPLAY_CORNERS` to the runtime.
  void reportDisplayCorners(NvDisplayCornerRadiiData corners) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    final clean = corners.sanitized();
    if (env.lastDisplayCorners == clean) return;
    try {
      if (env.pushSink case final sink?) {
        sink(nvServiceWindow, nvEventWindowDisplayCorners, clean.encodeLeBytes());
      } else {
        session.pushDisplayCorners(clean);
      }
      env.lastDisplayCorners = clean;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Pushes deduplicated safe-area, keyboard, display-cutout, and display-corner reports from
  /// Flutter `MediaQueryData`; no cutout or corner report while the view has no place yet.
  void reportWindowMetrics({
    required double safeTop, required double safeRight, required double safeBottom, required double safeLeft,
    required Uint8List? displayCutoutReport,
    NvDisplayCornerRadiiData? displayCornerRadii,
    double? keyboardBottom,
  }) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    final sa = (safeTop, safeRight, safeBottom, safeLeft);
    if (env.lastSafeArea != sa) {
      try {
        if (env.pushSink case final sink?) {
          sink(nvServiceWindow, nvEventWindowSafeAreaInsets, encodeSafeAreaInsets(safeTop, safeRight, safeBottom, safeLeft));
        } else {
          session.pushSafeAreaInsets(safeTop, safeRight, safeBottom, safeLeft);
        }
        env.lastSafeArea = sa;
      } on RuntimeException catch (e, st) { _report(e, st); }
    }
    if (keyboardBottom != null) reportKeyboardInsets(height: keyboardBottom);
    if (displayCutoutReport != null && !listEquals(env.lastCutout, displayCutoutReport)) {
      try {
        _emitWindowEvent(env, nvEventWindowDisplayCutoutReport, displayCutoutReport);
        env.lastCutout = displayCutoutReport;
      } on RuntimeException catch (e, st) { _report(e, st); }
    }
    if (displayCornerRadii != null) reportDisplayCorners(displayCornerRadii);
  }

  /// Schedules a just-attached app's first tick, or holds it until a view reports its leaves.
  void _scheduleAttachedTick() {
    final env = _hostEnvironment[this];
    if (env != null && !env.viewReported) {
      env.awaitingLeaves = true;
    } else {
      scheduleTick();
    }
  }
}
