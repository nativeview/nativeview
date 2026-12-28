part of 'canvas_controller.dart';

/// Host environment state of one real [NvCanvasController] (absent on `implements` test doubles).
final class _HostEnvironment {
  /// Table keys last pushed to the runtime (`null` before the first successful push).
  List<Key64>? reported;
  /// Last pushed safe-area insets `(top, right, bottom, left)`.
  (double, double, double, double)? lastSafeArea;
  /// Last pushed display cutout wire payload.
  List<int>? lastCutout;
  /// Last pushed display corner radii.
  NvDisplayCornerRadiiData? lastDisplayCorners;
  /// Set once a view reported its leaves through [NvCanvasHostEnvironment.reportHostLeaves].
  bool viewReported = false;
  /// Set while an attached app waits for a view's leaf report before its first scheduled tick.
  bool awaitingLeaves = false;
}

final Expando<_HostEnvironment> _hostEnvironment = Expando<_HostEnvironment>('nvHostEnvironment');

/// Host environment report of [NvCanvasController] (`NV_EVENT_WINDOW_HOST_ENVIRONMENT`).
extension NvCanvasHostEnvironment on NvCanvasController {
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
      session.pushHostEnvironment(nvHostToolkitFlutter, keys);
      env.reported = keys;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Whether scheduled ticks wait for a view's leaf report (see [reportHostLeaves]).
  bool get _awaitingHostLeaves => _hostEnvironment[this]?.awaitingLeaves ?? false;

  /// Last display corner radii pushed to the runtime (for diagnostics and tests).
  NvDisplayCornerRadiiData? get reportedDisplayCorners => _hostEnvironment[this]?.lastDisplayCorners;

  /// Pushes deduplicated `NV_EVENT_WINDOW_DISPLAY_CORNERS` to the runtime.
  void reportDisplayCorners(NvDisplayCornerRadiiData corners) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    final clean = corners.sanitized();
    if (env.lastDisplayCorners == clean) return;
    try {
      session.pushDisplayCorners(clean);
      env.lastDisplayCorners = clean;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Pushes deduplicated safe-area, display-cutout, and display-corner reports from Flutter
  /// `MediaQueryData`; no cutout or corner report while the view has no place in the window yet.
  void reportWindowMetrics({
    required double safeTop, required double safeRight, required double safeBottom, required double safeLeft,
    required Uint8List? displayCutoutReport,
    NvDisplayCornerRadiiData? displayCornerRadii,
  }) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    final sa = (safeTop, safeRight, safeBottom, safeLeft);
    if (env.lastSafeArea != sa) {
      try {
        session.pushSafeAreaInsets(safeTop, safeRight, safeBottom, safeLeft);
        env.lastSafeArea = sa;
      } on RuntimeException catch (e, st) { _report(e, st); }
    }
    if (displayCutoutReport != null && !listEquals(env.lastCutout, displayCutoutReport)) {
      try {
        session.pushDisplayCutoutReport(displayCutoutReport);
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
