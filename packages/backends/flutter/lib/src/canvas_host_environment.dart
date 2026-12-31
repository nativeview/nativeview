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

/// Exact port of `nativeview_abi::keyboard::keyboard_reveal_limit`: layout y a focused node's
/// bottom edge must stay above while a keyboard shows, or `null` when hidden/invalid.
double? resolveKeyboardRevealLimit(
  double layoutHeight,
  double keyboardHeight, {
  required bool visible,
  required bool osAdjustsResize,
}) {
  if (!visible || !layoutHeight.isFinite || layoutHeight <= 0.0) return null;
  final covered = osAdjustsResize
      ? 0.0
      : (keyboardHeight.isFinite && keyboardHeight > 0.0 ? keyboardHeight : 0.0);
  return math.max(0.0, layoutHeight - covered - nvKeyboardRevealMarginPx);
}

/// Exact port of `nativeview_abi::reveal::reveal_delta`: minimal 1D scroll delta bringing
/// `[targetStart, targetEnd]` into `[viewStart, viewEnd]`.
double computeKeyboardRevealDelta(double targetStart, double targetEnd, double viewStart, double viewEnd) {
  if (!targetStart.isFinite || !targetEnd.isFinite || !viewStart.isFinite || !viewEnd.isFinite || viewEnd <= viewStart) {
    return 0.0;
  }
  if (targetStart < viewStart) return targetStart - viewStart;
  if (targetEnd > viewEnd) return math.min(targetEnd - viewEnd, targetStart - viewStart);
  return 0.0;
}

/// Host environment state of one real [NvCanvasController] (absent on `implements` test doubles
/// unless attached via [NvCanvasHostEnvironment.attachHostEventSinkForTesting]).
final class _HostEnvironment {
  _HostEnvironment({this.pushSink, this.scrollToSink});

  /// Optional sink for unit/widget tests without a native `RuntimeSession`.
  final void Function(int serviceId, int eventId, Uint8List payload)? pushSink;
  /// Optional scroll sink for widget tests without a native `RuntimeSession`.
  final (double, double)? Function(int scrollerId, double x, double y)? scrollToSink;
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
  /// Reusable 4-byte little-endian `NV_EVENT_WINDOW_TEXT_SCALE` buffer (0 steady-state allocs).
  final Uint8List textScaleBuf = Uint8List(nvWindowTextScaleBytes);
  late final ByteData textScaleView = ByteData.view(textScaleBuf.buffer);
  /// Last pushed keyboard insets primitives (NaN / -1 before first push; zero record boxing).
  double lastKeyboardHeight = double.nan;
  double lastTextScale = double.nan;
  int lastKeyboardDurationMs = -1;
  int lastKeyboardFlags = -1;
  double lastSurfaceHeight = double.nan;
  final Map<int, ({double savedY, double lastRevealedY})> savedKeyboardScrolls =
      <int, ({double savedY, double lastRevealedY})>{};
  /// Reusable scratch buffers for zero-allocation keyboard reveal frames.
  final Set<int> revealAncestors = <int>{};
  final List<({int id, double x, double curY, double nextY, double cw, double ch})> revealPlan =
      <({int id, double x, double curY, double nextY, double cw, double ch})>[];
  final Map<int, ({double savedY, double lastRevealedY})> revealStale =
      <int, ({double savedY, double lastRevealedY})>{};
  final List<({int id, double x, double y, double cw, double ch})> restorePlan =
      <({int id, double x, double y, double cw, double ch})>[];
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
  void attachHostEventSinkForTesting(
    void Function(int serviceId, int eventId, Uint8List payload) sink, {
    (double, double)? Function(int scrollerId, double x, double y)? scrollTo,
  }) {
    _hostEnvironment[this] = _HostEnvironment(pushSink: sink, scrollToSink: scrollTo);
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

  /// Last OS dynamic text scale pushed to the runtime (for diagnostics and tests).
  double? get reportedTextScale {
    final v = _hostEnvironment[this]?.lastTextScale;
    return (v == null || v.isNaN) ? null : v;
  }

  /// Pushes deduplicated `NV_EVENT_WINDOW_TEXT_SCALE` (4B LE float32, clamped to `[0.5, 3.5]`).
  void reportTextScale(double scale) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed || !scale.isFinite || scale <= 0.0) return;
    final clamped = scale < 0.5 ? 0.5 : (scale > 3.5 ? 3.5 : scale);
    env.textScaleView.setFloat32(0, clamped, Endian.little);
    final wireScale = env.textScaleView.getFloat32(0, Endian.little);
    if (env.lastTextScale == wireScale) return;
    try {
      _emitWindowEvent(env, nvEventWindowTextScale, env.textScaleBuf);
      env.lastTextScale = wireScale;
    } on RuntimeException catch (e, st) {
      _report(e, st);
    }
  }

  /// Pushes deduplicated `NV_EVENT_WINDOW_KEYBOARD_INSETS` (8B LE, zero steady-state allocations)
  /// and scrolls occluded focused nodes above an overlaying keyboard (restoring cleanly on dismiss).
  void reportKeyboardInsets({
    required double height,
    int animationDurationMs = 0,
    int? flags,
    double? surfaceHeight,
  }) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed) return;
    if (surfaceHeight != null && surfaceHeight.isFinite && surfaceHeight > 0.0) {
      env.lastSurfaceHeight = surfaceHeight;
    }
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
      return;
    }
    final visible = (cleanFlags & nvKeyboardInsetFlagVisible) != 0 && wireH > 0.5;
    if (visible) {
      revealFocusedAboveKeyboard(surfaceHeight: surfaceHeight);
    } else {
      restoreKeyboardScrollReveals();
    }
  }

  (double, double)? _keyboardScrollTo(_HostEnvironment env, int scrollerId, double x, double y) {
    if (env.scrollToSink case final sink?) return sink(scrollerId, x, y);
    return env.pushSink != null ? null : _scrollTo(scrollerId, x, y);
  }

  /// Restores any scene scroll containers shifted by [revealFocusedAboveKeyboard] unless the user
  /// scrolled away manually while the keyboard was open.
  void restoreKeyboardScrollReveals() {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed || env.savedKeyboardScrolls.isEmpty) return;
    env.revealStale
      ..clear()
      ..addAll(env.savedKeyboardScrolls);
    env.savedKeyboardScrolls.clear();
    _restoreScrollSubset(env, env.revealStale);
    env.revealStale.clear();
  }

  void _restoreScrollSubset(_HostEnvironment env, Map<int, ({double savedY, double lastRevealedY})> subset) {
    final plan = env.restorePlan..clear();
    withTree((t) {
      for (final entry in subset.entries) {
        final idx = t.s.indexOf(entry.key);
        if (idx <= 0 || !t.s.isLive(idx) || !t.isScrollContainer(idx)) continue;
        final vp = t.rectOf(idx);
        final content = t.contentSize(idx);
        final maxY = math.max(0.0, content.height - vp.height);
        final cur = t.scrollShift(idx);
        final curY = cur.dy;
        final targetY = (curY - entry.value.lastRevealedY).abs() <= 1.0
            ? entry.value.savedY.clamp(0.0, maxY).toDouble()
            : curY.clamp(0.0, maxY).toDouble();
        if ((targetY - curY).abs() > 0.5) {
          plan.add((id: entry.key, x: cur.dx, y: targetY, cw: content.width, ch: content.height));
        }
      }
    });
    for (final p in plan) {
      if (isDisposed) return;
      final moved = _keyboardScrollTo(env, p.id, p.x, p.y);
      if (moved != null && env.pushSink == null) {
        dispatch([RuntimeEvent.scroll(p.id, moved.$1, moved.$2, p.cw, p.ch, timestampUs: _nowUs())]);
      }
    }
    plan.clear();
  }

  /// Scrolls vertical ancestor scroll containers of [focusedNodeId] so the focused node clears an
  /// active keyboard (clamped by [resolveKeyboardRevealLimit], supporting both Overlay and Resize).
  bool revealFocusedAboveKeyboard({double? surfaceHeight}) {
    final env = _hostEnvironment[this];
    if (env == null || isDisposed || env.lastKeyboardFlags < 0) return false;
    final visible = (env.lastKeyboardFlags & nvKeyboardInsetFlagVisible) != 0 && env.lastKeyboardHeight > 0.5;
    final osResize = (env.lastKeyboardFlags & nvKeyboardInsetFlagOsAdjustsResize) != 0;
    final focused = focusedNodeId;
    if (!visible || focused == 0) return false;

    final activeAncestors = env.revealAncestors..clear();
    final plan = env.revealPlan..clear();
    withTree((t) {
      final layoutH = (surfaceHeight != null && surfaceHeight.isFinite && surfaceHeight > 0.0)
          ? surfaceHeight
          : (env.lastSurfaceHeight.isFinite && env.lastSurfaceHeight > 0.0
              ? env.lastSurfaceHeight
              : (t.root >= 0 ? t.rectOf(t.root).height : 0.0));
      final limitY =
          resolveKeyboardRevealLimit(layoutH, env.lastKeyboardHeight, visible: true, osAdjustsResize: osResize);
      if (limitY == null) return;
      final fIdx = t.s.indexOf(focused);
      if (fIdx <= 0 || !t.s.isLive(fIdx) || t.isDisplayNone(fIdx)) return;
      final targetRect = t.visualRect(fIdx);
      var targetTop = targetRect.top;
      var targetBottom = targetRect.bottom;

      var cur = fIdx;
      for (var step = 0; step < 512 && cur > 0; step++) {
        if (t.isTopLayerRoot(cur)) break;
        final pid = t.s.parentId(cur);
        if (pid == 0) break;
        final pIdx = t.s.indexOf(pid);
        if (pIdx <= 0 || !t.s.isLive(pIdx)) break;
        if (t.isScrollContainer(pIdx)) {
          final axes = t.scrollAxes(pIdx);
          if (axes == NvScrollAxes.vertical || axes == NvScrollAxes.both) {
            activeAncestors.add(pid);
            final vp = t.visualRect(pIdx);
            final content = t.contentSize(pIdx);
            final maxY = math.max(0.0, content.height - vp.height);
            final shift = t.scrollShift(pIdx);
            final curY = shift.dy;
            final effBottom = math.min(vp.bottom, limitY);
            if (effBottom > vp.top && maxY > 0.5) {
              final dy = computeKeyboardRevealDelta(targetTop, targetBottom, vp.top, effBottom);
              if (dy.abs() > 0.5) {
                final nextY = (curY + dy).clamp(0.0, maxY).toDouble();
                final clampedDy = nextY - curY;
                if (clampedDy.abs() > 0.5) {
                  plan.add((id: pid, x: shift.dx, curY: curY, nextY: nextY, cw: content.width, ch: content.height));
                  targetTop -= clampedDy;
                  targetBottom -= clampedDy;
                }
              }
            }
          }
        }
        cur = pIdx;
      }
    });

    if (env.savedKeyboardScrolls.isNotEmpty) {
      final stale = env.revealStale..clear();
      env.savedKeyboardScrolls.removeWhere((id, rec) {
        if (activeAncestors.contains(id)) return false;
        stale[id] = rec;
        return true;
      });
      if (stale.isNotEmpty) {
        _restoreScrollSubset(env, stale);
        stale.clear();
      }
    }

    var scrolledAny = false;
    for (final p in plan) {
      if (isDisposed) return scrolledAny;
      final moved = _keyboardScrollTo(env, p.id, p.x, p.nextY);
      if (moved == null) continue;
      final actualY = moved.$2;
      final existing = env.savedKeyboardScrolls[p.id];
      env.savedKeyboardScrolls[p.id] = (savedY: existing?.savedY ?? p.curY, lastRevealedY: actualY);
      if (env.pushSink == null) {
        dispatch([RuntimeEvent.scroll(p.id, moved.$1, actualY, p.cw, p.ch, timestampUs: _nowUs())]);
      }
      scrolledAny = true;
    }
    plan.clear();
    return scrolledAny;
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
