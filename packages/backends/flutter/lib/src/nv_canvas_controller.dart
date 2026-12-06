/// Flutter-side owner of one `libnv_runtime` surface: drives ticks from the frame scheduler,
/// forwards input, and exposes the published scene to painting, hit-testing, and semantics.
library;

import 'dart:async' show Timer;
import 'dart:ffi' as ffi;
import 'dart:math' as math;
import 'dart:ui' show Offset, Size;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/nv_host_ffi.dart';

import 'scene_painter.dart';
import 'scene_tree.dart';

/// [NvSceneResources] over the session's `resource_payload`: valid inside [NvCanvasController.withTree].
final class _SessionResources implements NvSceneResources {
  _SessionResources(this.session);

  final RuntimeSession session;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = session.resourcePayload(resourceId);
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}

/// Owns a [RuntimeSession] on the UI isolate. Runtime work happens only on scheduled frames:
/// the runtime's wake callback, viewport changes, input, and scrolling schedule one coalesced
/// `tick`, and a tick that publishes a new frame notifies listeners (repaint + semantics).
class NvCanvasController extends ChangeNotifier {
  /// Wraps [session] (owned: disposed with this controller).
  NvCanvasController(this.session, {this.defaultFontFamily, this.onEvent}) {
    session.setWakeListener(scheduleTick);
  }

  /// Creates a surface on `libnv_runtime` ([runtimeLibrary] path, else the platform default; iOS
  /// uses the process image) and attaches [app] when given.
  factory NvCanvasController.open({
    String? runtimeLibrary,
    ffi.DynamicLibrary? app,
    String appSymbol = 'nv_get_interface',
    String? defaultFontFamily,
    ValueChanged<RuntimeEvent>? onEvent,
  }) {
    final controller = NvCanvasController(RuntimeSession(RuntimeApi.open(runtimeLibrary), width: 1, height: 1, scaleFactor: 1),
        defaultFontFamily: defaultFontFamily, onEvent: onEvent);
    if (app != null) {
      try {
        controller.attachApp(app, symbol: appSymbol);
      } on Object {
        controller.dispose();
        rethrow;
      }
    }
    return controller;
  }

  final RuntimeSession session;

  /// Font family for text without an explicit `Typography.font_family`.
  final String? defaultFontFamily;

  /// Observes every input event this controller dispatches (after dispatch).
  ValueChanged<RuntimeEvent>? onEvent;

  /// Receives app-emitted events (`drain_emitted_events`, drained after every [tick]).
  ValueChanged<RuntimeEvent>? onAppEvent;

  /// Published resource payloads (`resource_payload`) for painters; valid inside [withTree].
  late final NvSceneResources resources = _SessionResources(session);

  /// Last tick / dispatch failure (also reported through [FlutterError.reportError]).
  Exception? lastError;

  /// Visit marks reused by every [scrollableAt] walk (epoch-stamped, no per-walk allocation).
  final NvTreeWalk _walk = NvTreeWalk();

  bool _tickScheduled = false;
  int? _frameCallbackId;
  Timer? _deferredTickTimer;
  final Stopwatch _clock = Stopwatch()..start();
  int _lastTickDemand = nvTickDemandIdle;
  Duration? _lastFrame;
  double _lastDelta = 0;

  /// Latest `nvTickDemand*` returned by `session.tickEx`.
  int get lastTickDemand => _lastTickDemand;

  /// `true` while a one-shot `AFTER_MS` timer is armed.
  bool get hasDeferredTickTimer => _deferredTickTimer?.isActive ?? false;

  /// Longest frame step fed to the runtime: the first frame after an idle period (or a long
  /// stall) advances animations by at most this, never by the wall-clock gap.
  static const double maxFrameDelta = 0.1;

  /// `dt` (seconds) of the most recent scheduled tick.
  double get lastFrameDelta => _lastDelta;
  int _frames = 0;
  Size _viewport = Size.zero;
  double _scale = 0;

  bool get isDisposed => session.isDisposed;

  /// `true` when events target a local runtime rather than an asynchronous paired server.
  bool get dispatchIsSynchronous => !isPairConnected;

  /// Published frames observed so far.
  int get frameCount => _frames;

  bool get isPairConnected => session.isPairConnected;

  void attachApp(ffi.DynamicLibrary app, {String symbol = 'nv_get_interface'}) {
    session.attachAppLibrary(app, symbol: symbol);
    scheduleTick();
  }

  void detachApp() {
    session.detachApp();
    scheduleTick();
  }

  /// Mirrors a dev server's surface (`nv://` pair URI); frames arrive through the wake callback.
  void pair(String uri, {String token = ''}) {
    session.pairConnect(uri, token: token);
    scheduleTick();
  }

  void unpair() {
    session.pairDisconnect();
    scheduleTick();
  }

  /// Replays one `NV02` frame (no app or pairing attached).
  void submitFrame(Uint8List nv02) {
    session.submitNv02(nv02);
    scheduleTick();
  }

  /// Forwards embedding-host props to the attached app (`set_props`); `true` (and a scheduled
  /// tick) when the app re-renders, `false` when nothing changed or the app takes no props.
  bool setProps(Map<String, Object?> props) {
    try {
      if (!session.setProps(props)) {
        return false;
      }
    } on RuntimeException catch (e) {
      if (e.status == NvRuntimeStatus.unsupported) {
        return false;
      }
      rethrow;
    }
    scheduleTick();
    return true;
  }

  /// Restores a `RuntimeSession.snapshotState` result into the app and schedules the re-render.
  void restoreState(Uint8List state) {
    session.restoreState(state);
    scheduleTick();
  }

  /// Applies one `NV_HOT_PATCH` hot patch; `true` (and a scheduled tick) when it changed the app.
  bool applyHotPatch(Uint8List patch) {
    if (!session.applyHotPatch(patch)) {
      return false;
    }
    scheduleTick();
    return true;
  }

  /// Sends imperative command [name] to the attached app as a `Custom` event on the root node,
  /// with [args] as its structured value (codegen `#[nv_hybrid_view]` `#[method]` commands).
  void sendCommand(String name, [Map<String, Object?> args = const <String, Object?>{}]) =>
      dispatch([RuntimeEvent.custom(rootNodeId, name, value: args, timestampUs: _nowUs())]);

  /// Lays the surface out at [size] logical points (no-op when unchanged, empty, or with a
  /// non-finite / non-positive [devicePixelRatio]). The new size is remembered only once the
  /// runtime accepted it, so a refused one is retried on the next layout.
  void setViewport(Size size, double devicePixelRatio) {
    if (size.isEmpty ||
        !size.isFinite ||
        !devicePixelRatio.isFinite ||
        devicePixelRatio <= 0 ||
        (size == _viewport && devicePixelRatio == _scale)) {
      return;
    }
    session.setViewport(size.width, size.height, devicePixelRatio);
    _viewport = size;
    _scale = devicePixelRatio;
    scheduleTick();
  }

  double? _touchSlop;

  /// The core `PointerTable` capacity in effect (the `maxPointers` this controller reported).
  int get maxPointers => _maxPointers;
  final int _maxPointers = NvGesturePolicy.maxActivePointers;

  /// Reports the gesture settings the core pointer stage uses: Flutter's device touch slop
  /// (`MediaQuery.gestureSettings`); Flutter exposes no OS value for the rest, so they are the
  /// shared `NvGesturePolicy` defaults. No-op when unchanged.
  void setGestureSettings({required double touchSlop}) {
    if (touchSlop == _touchSlop) {
      return;
    }
    session.setGestureSettings(
      touchSlopDp: touchSlop,
      mouseDragSlopPx: NvGesturePolicy.mouseDragSlopPx.toDouble(),
      longPressMs: NvGesturePolicy.longPressMs,
      doubleTapMs: NvGesturePolicy.doubleTapMs,
      minFlingDpS: NvGesturePolicy.minFlingDpS.toDouble(),
      maxPointers: _maxPointers,
    );
    _touchSlop = touchSlop;
  }

  /// Dispatches [events] in order and schedules the follow-up tick.
  void dispatch(List<RuntimeEvent> events) {
    if (events.isEmpty || isDisposed) {
      return;
    }
    try {
      session.dispatchEvents(events);
    } on Exception catch (e, st) {
      // RuntimeException, or a value the ABI cannot carry (BinCodecException); ArgumentError
      // (unsupported value type, lone surrogate) is a caller bug and propagates.
      _report(e, st);
      return;
    }
    final listener = onEvent;
    if (listener != null) {
      events.forEach(listener);
    }
    scheduleTick();
  }

  /// Scrolls container [nodeId] by [delta]; returns the clamped offset, reports it to the app as
  /// a `Scroll` event, and schedules the tick that publishes it.
  Offset? scrollBy(int nodeId, Offset delta) {
    final (double, double) at;
    try {
      at = session.scrollBy(nodeId, delta.dx, delta.dy);
    } on RuntimeException catch (e, st) {
      _report(e, st);
      return null;
    }
    final content = withTree((t) {
      final i = t.s.indexOf(nodeId);
      return i < 0 ? Size.zero : t.contentSize(i);
    });
    dispatch([RuntimeEvent.scroll(nodeId, at.$1, at.$2, content.width, content.height, timestampUs: _nowUs())]);
    return Offset(at.$1, at.$2);
  }

  /// Raw `NodeId` of the runtime's deepest event target under [point], or `null`.
  int? hitTest(Offset point) => isDisposed ? null : session.hitTest(point.dx, point.dy);

  /// Raw `NodeId` of the deepest scroll container under [point], or `null`.
  int? scrollableAt(Offset point) => withTree((t) {
        final i = t.deepestAt(point, t.isScrollContainer, walk: _walk);
        return i == null ? null : t.s.nodeId(i);
      });

  /// Dispatches a non-bubbling `"close"` custom event to every overlay of [nodeIds] (front to
  /// back), in one batch.
  void dispatchClose(List<int> nodeIds) {
    final ts = _nowUs();
    dispatch([for (final id in nodeIds) RuntimeEvent.custom(id, 'close', flags: nvEventFlagNoBubble, timestampUs: ts)]);
  }

  /// The runtime's `close_target` scene fact of the latest published frame: the overlay an
  /// unconsumed `Escape` / `GoBack` key down closes (`0`: none). Drives the synchronous "consume
  /// Back?" answers ([PopScope.canPop], [KeyEventResult]).
  ValueListenable<int> get closeRequestTarget => _closeRequestTarget;
  final ValueNotifier<int> _closeRequestTarget = ValueNotifier<int>(0);

  /// The focused node (raw `NodeId`), `0` when none. The canvas owns focus: a primary press moves
  /// it ([focusOnPress]) and the runtime hears it as `Focus` / `Blur`. Every published frame
  /// validates it against the runtime's `focusable` fact: a node removed, hidden, disabled or
  /// closed drops it (keys then go to the root).
  int get focusedNodeId => _focused;
  int _focused = 0;

  /// Reports an interactive overlay widget's focus transition to the runtime (`Focus` / `Blur`)
  /// and keeps [focusedNodeId] synchronized so close-request keys target it.
  void reportFocus(int nodeId, {required bool focused}) {
    if (isDisposed || nodeId == 0) {
      return;
    }
    if (focused) {
      _focused = nodeId;
    } else if (_focused == nodeId) {
      _focused = 0;
    }
    dispatch([RuntimeEvent.focus(nodeId, focused: focused, timestampUs: _nowUs())]);
  }

  /// Moves focus for a primary press on raw press hit [hit] ([pressHit]; `0`: nothing hit) by the
  /// engine's press-focus rule ([PressFocus.pressFocusTarget]), sending `Blur` / `Focus` on a change.
  void focusOnPress(int hit) {
    if (isDisposed) {
      return;
    }
    final current = focusedNodeId;
    final next = hit == 0 ? 0 : withTree((t) => t.s.pressFocusTarget(hit, current));
    if (next == current) {
      return;
    }
    _focused = next;
    final ts = _nowUs();
    dispatch([
      if (current != 0) RuntimeEvent.focus(current, focused: false, timestampUs: ts),
      if (next != 0) RuntimeEvent.focus(next, timestampUs: ts),
    ]);
  }

  final CloseKeyPress _closeKeys = CloseKeyPress();

  /// Forwards a DOWN ([down]; [repeat] for auto-repeat) or UP of close-request key [key] (`Escape`,
  /// `GoBack`) as a plain key to the focused node, else the root, so a focused widget that
  /// handles it sees it first; the runtime turns an unconsumed first DOWN into the overlay's
  /// `close` ([INV:close-request-single-path]: hosts never send `close` for these keys). Returns
  /// whether the host consumes the event: decided on the press's first DOWN from
  /// [closeRequestTarget] and kept for its repeats and UP ([CloseKeyPress]); otherwise the
  /// platform keeps its default (pop the route).
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) {
    if (isDisposed) {
      return false;
    }
    final bool consumed;
    if (down) {
      consumed = _closeKeys.down(key, repeat: repeat, closeTarget: _closeRequestTarget.value);
    } else {
      final up = _closeKeys.up(key);
      if (up & closeKeyUpForward == 0) {
        return false; // an UP without a recorded DOWN is dropped
      }
      consumed = up & closeKeyUpConsumed != 0;
    }
    final target = focusedNodeId;
    dispatch([
      RuntimeEvent.key(down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp, target != 0 ? target : rootNodeId,
          key, code,
          modifiers: repeat ? nvEventFlagModRepeat : 0, timestampUs: _nowUs()),
    ]);
    return consumed;
  }

  /// One whole press of [key] (DOWN then UP), for platform actions without key events (system
  /// Back); returns whether it is consumed.
  bool forwardCloseKeyPress(String key, {String code = ''}) {
    final consumed = forwardCloseKey(key, code: code, down: true);
    forwardCloseKey(key, code: code, down: false);
    return consumed;
  }

  /// Advances focus via the runtime's unified `FocusTraversalPolicy` (`nvFocusDirNext` /
  /// `nvFocusDirPrev`), dispatching `Blur`/`Focus` events and ticking if `SCROLL_INTO_VIEW` moved
  /// a scroll container. Defaults to `NO_WRAP | SCROLL_INTO_VIEW` so embedded surfaces yield Tab
  /// cleanly to sibling Flutter widgets at the boundary (and clears `_focused` with a `Blur` on
  /// exit); modals still trap unconditionally. Returns `true` when focus moved or an active modal
  /// trapped Tab.
  bool traverseFocus({
    required bool reverse,
    int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
  }) {
    if (isDisposed) {
      return false;
    }
    final dir = reverse ? nvFocusDirPrev : nvFocusDirNext;
    final ({int target, int flags}) outcome;
    try {
      outcome = session.focusTraverse(focusedNodeId, dir, flags: flags);
    } on RuntimeException catch (e, st) {
      _report(e, st);
      return false;
    }
    if ((outcome.flags & nvFocusTraverseOutScrolled) != 0) {
      tick();
    }
    final next = outcome.target;
    final trapped = (outcome.flags & nvFocusTraverseOutTrapped) != 0;
    final prev = focusedNodeId;
    if (next == 0) {
      if (!trapped && prev != 0) {
        _focused = 0;
        dispatch([RuntimeEvent.focus(prev, focused: false, timestampUs: _nowUs())]);
      }
      return trapped;
    }
    if (next != prev) {
      _focused = next;
      final ts = _nowUs();
      dispatch([
        if (prev != 0) RuntimeEvent.focus(prev, focused: false, timestampUs: ts),
        RuntimeEvent.focus(next, timestampUs: ts),
      ]);
    }
    return true;
  }

  /// The press hit at [point]: the runtime's deepest painted node (raw `NodeId`, `0`: nothing
  /// painted; `hit_test_painted`, which honors `pointer-events`, `visibility`, transforms, clips
  /// and paragraph runs), hit-tested once per press and fed to both [topLayerPress] and
  /// [focusOnPress]. `null` when unknown (disposed, or the runtime could not answer): the caller
  /// skips the press policy instead of treating the press as outside every overlay.
  int? pressHit(Offset point) {
    if (isDisposed) {
      return null;
    }
    try {
      return session.hitTestPainted(point.dx, point.dy);
    } on RuntimeException {
      return null;
    }
  }

  /// Outcome of a primary pointer DOWN at [point] on press hit [hit] against the open top-layer
  /// overlays; [dismiss] receives every overlay a light dismiss closes, front to back.
  TopLayerPress topLayerPress(Offset point, int hit, [void Function(int nodeId)? dismiss]) => isDisposed
      ? (outcome: OverlayPress.none, target: 0, modalBarrier: false)
      : withTree((t) => t.topLayerPress(point, hit, dismiss));

  /// `true` when [point] lands on a modal or scrim backdrop that blocks background scrolling.
  bool isBlockedByModalBackdrop(Offset point) => !isDisposed && withTree((t) => t.isBlockedByModalBackdrop(point, walk: _walk));

  /// Runs [read] over the current published frame (not re-entrant; never across a tick).
  T withTree<T>(T Function(NvSceneTree tree) read) => session.withScene((s) => read(NvSceneTree(s)));

  void _cancelDeferredTick() {
    _deferredTickTimer?.cancel();
    _deferredTickTimer = null;
  }

  /// Applies one `tickEx` demand outcome to frame/timer scheduling (exposed for pacing tests).
  @visibleForTesting
  void applyTickDemand(int demand, int nextTickMs) {
    _lastTickDemand = demand;
    if (isDisposed) {
      _cancelDeferredTick();
      return;
    }
    if (demand == nvTickDemandNextFrame) {
      _cancelDeferredTick();
      scheduleTick();
    } else if (demand == nvTickDemandAfterMs) {
      _cancelDeferredTick();
      final delayMs = math.max(1, nextTickMs);
      _deferredTickTimer = Timer(Duration(milliseconds: delayMs), () {
        _deferredTickTimer = null;
        scheduleTick();
      });
    } else {
      _cancelDeferredTick();
    }
  }

  /// Requests one coalesced tick on the next frame (safe from the wake callback).
  void scheduleTick() {
    if (_tickScheduled || isDisposed) {
      return;
    }
    _cancelDeferredTick();
    _tickScheduled = true;
    _frameCallbackId = SchedulerBinding.instance.scheduleFrameCallback(_onFrame);
    SchedulerBinding.instance.scheduleFrame();
  }

  /// Broadcasts OS memory pressure to the runtime's `MemoryPressureHub` (`null` when disposed).
  MemoryTrimReport? notifyMemoryPressure(NvMemoryPressureLevel level) {
    if (isDisposed) {
      return null;
    }
    try {
      return session.notifyMemoryPressure(level);
    } on RuntimeException catch (e, st) {
      _report(e, st);
      return null;
    }
  }

  /// Ticks the runtime now via `tickEx`; `true` when a new frame was published.
  bool tick([double dtSeconds = 0]) {
    if (isDisposed) {
      return false;
    }
    final TickOutcome outcome;
    try {
      outcome = session.tickEx(dtSeconds, _clock.elapsedMilliseconds);
    } on RuntimeException catch (e, st) {
      _lastTickDemand = nvTickDemandIdle;
      _cancelDeferredTick();
      _report(e, st);
      return false;
    }
    applyTickDemand(outcome.demand, outcome.nextTickMs);
    // A failed drain must not hide the frame that was just published.
    var emitted = const <RuntimeEvent>[];
    try {
      emitted = session.drainEmittedEvents();
    } on Exception catch (e, st) {
      _report(e, st);
    }
    try {
      if (onAppEvent case final listener?) {
        for (final event in emitted) {
          if (isDisposed) {
            break;
          }
          listener(event);
        }
      }
    } finally {
      // A throwing app-event listener must not hide the published frame from painting.
      if (outcome.changed && !isDisposed) {
        _frames++;
        _closeRequestTarget.value = withTree((t) => t.s.facts.closeTarget);
        if (_focused != 0 && !withTree((t) => t.s.isFocusable(_focused))) {
          _focused = 0;
        }
        notifyListeners();
      }
    }
    return outcome.changed && !isDisposed;
  }

  void _onFrame(Duration timestamp) {
    _frameCallbackId = null;
    _tickScheduled = false;
    final last = _lastFrame;
    _lastDelta = last == null ? 0 : ((timestamp - last).inMicroseconds / 1e6).clamp(0.0, maxFrameDelta);
    tick(_lastDelta);
    // Only continuous NEXT_FRAME chains carry frame-to-frame dt; IDLE / AFTER_MS reset dt to 0.
    _lastFrame = _lastTickDemand == nvTickDemandNextFrame ? timestamp : null;
  }

  void _report(Exception e, StackTrace st) {
    lastError = e;
    FlutterError.reportError(FlutterErrorDetails(exception: e, stack: st, library: 'nativeview_flutter'));
  }

  static int _nowUs() => DateTime.now().microsecondsSinceEpoch;

  @override
  void dispose() {
    if (_frameCallbackId case final id?) {
      SchedulerBinding.instance.cancelFrameCallbackWithId(id);
      _frameCallbackId = null;
    }
    _tickScheduled = false;
    _cancelDeferredTick();
    session.dispose();
    _closeRequestTarget.dispose();
    super.dispose();
  }
}
