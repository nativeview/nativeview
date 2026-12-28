/// Flutter-side owner of one `libnv_runtime` surface: drives ticks from the frame scheduler,
/// forwards input, and exposes the published scene to painting, hit-testing, and semantics.
library;

import 'dart:async' show Timer, unawaited;
import 'dart:ffi' as ffi;
import 'dart:math' as math;
import 'dart:ui' show Offset, Rect, Size, TextDirection;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart' show TextPainter, TextPosition, TextSelection, TextSpan;
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart' show Clipboard, ClipboardData;
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'canvas_focus.dart';
import 'canvas_keys.dart' show nvIsInteractiveActivationNode;
import 'scene_style.dart' show NvTextStyle, nvDecodeFontSettings, nvResolveTextRes;
import 'scene_text_keys.dart';
import 'scene_text_measure.dart';
import 'scene_tree.dart';
import 'scroll_paging.dart';
import 'scrub_haptics.dart';
import 'table_dispatch.dart' show NvTableLeaf;
import 'table_overlay.dart';

part 'canvas_color_scheme.dart';
part 'canvas_host_environment.dart';
part 'canvas_leaf_measurer.dart';
part 'canvas_selection.dart';

/// Owns a [RuntimeSession] on the UI isolate. Runtime work happens only on scheduled frames:
/// the runtime's wake callback, viewport changes, input, and scrolling schedule one coalesced
/// `tick`, and a tick that publishes a new frame notifies listeners (repaint + semantics).
class NvCanvasController extends ChangeNotifier {
  /// Wraps [session] (owned: disposed with this controller).
  NvCanvasController(
    this.session, {
    this.defaultFontFamily,
    this.onEvent,
    Iterable<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays,
  }) {
    _leafMeasurerState[this] = <Key64, NvTableOverlay<NvOverlayNodeSnapshot>>{};
    _tryDispatchers[this] = _tryDispatch;
    _canvasNotifiers[this] = () { if (!isDisposed) notifyListeners(); };
    session.setWakeListener(scheduleTick);
    session.setParagraphMeasurer(_paragraphs.measure, hitTest: _paragraphs.hitTest, layoutPlaceholders: _paragraphs.layoutPlaceholders);
    NvScrollPagingCoordinator.attach(this, _scrollPaging);
    if (overlays != null) syncOverlayLeafMeasurers(overlays);
    _startHostEnvironment(overlays ?? const <NvTableLeaf>[]);
  }

  /// Creates a surface on `libnv_runtime` ([runtimeLibrary] path, else the platform default; iOS
  /// uses the process image) and attaches [app] when given.
  factory NvCanvasController.open({
    String? runtimeLibrary,
    ffi.DynamicLibrary? app,
    String appSymbol = 'nv_get_interface',
    String? defaultFontFamily,
    ValueChanged<RuntimeEvent>? onEvent,
    Iterable<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays,
  }) {
    final controller = NvCanvasController(
      RuntimeSession(RuntimeApi.open(runtimeLibrary), width: 1, height: 1, scaleFactor: 1),
      defaultFontFamily: defaultFontFamily,
      onEvent: onEvent,
      overlays: overlays,
    );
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
  late final NvFlutterParagraphMeasurer _paragraphs =
      NvFlutterParagraphMeasurer(defaultFontFamily: defaultFontFamily, devicePixelRatio: () => _scale);

  /// Paragraphs the installed runtime measurer / hit-tester holds shaped (trimmed on memory pressure).
  @visibleForTesting
  int get cachedParagraphCount => _paragraphs.cachedParagraphs;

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
  late final NvScrollPagingCoordinator _scrollPaging = NvScrollPagingCoordinator(NvScrollPagingHost(
    isDisposed: () => isDisposed, isAbsorbingFrame: () => isAbsorbingFrame, hasScheduledTick: () => _tickScheduled,
    withTree: withTree, scrollBy: _scrollByForPaging, dispatch: dispatch, tick: tick, nowUs: _nowUs,
  ));

  (double, double)? _scrollByForPaging(int id, double dx, double dy) {
    try { return session.scrollBy(id, dx, dy); } on RuntimeException catch (e, st) { _report(e, st); return null; }
  }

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
  bool get isAbsorbingFrame => _absorbDepth > 0;

  /// `true` when events target a local runtime rather than an asynchronous paired server.
  bool get dispatchIsSynchronous => !isPairConnected;

  /// Published frames observed so far.
  int get frameCount => _frames;

  bool get isPairConnected => session.isPairConnected;

  void attachApp(ffi.DynamicLibrary app, {String symbol = 'nv_get_interface'}) {
    session.attachAppLibrary(app, symbol: symbol);
    _resetOverlayFocus();
    _scheduleAttachedTick();
  }

  void detachApp() {
    session.detachApp();
    _resetOverlayFocus();
    scheduleTick();
  }

  /// Mirrors a dev server's surface (`nv://` pair URI); frames arrive through the wake callback.
  void pair(String uri, {String token = ''}) {
    session.pairConnect(uri, token: token);
    _resetOverlayFocus();
    scheduleTick();
  }

  void unpair() {
    session.pairDisconnect();
    _resetOverlayFocus();
    scheduleTick();
  }

  /// Replays one `NV02` frame (no app or pairing attached).
  void submitFrame(Uint8List nv02) {
    if (isDisposed) return;
    final focusedBefore = _focusedNode.value;
    session.submitNv02(nv02);
    if (!isDisposed) _absorbFrame(focusedBefore);
  }

  void _absorbFrame(int focusedBefore) {
    if (isDisposed) return;
    _frames++;
    _absorbDepth++;
    _needsNotify = true;
    try {
      final (:closeTarget, :handlesBack, :epoch) = withTree((t) =>
          (closeTarget: t.s.facts.closeTarget, handlesBack: t.s.facts.backHandler != 0, epoch: t.s.sceneEpoch));
      final effectiveBefore = _overlayFocus.onEpoch(epoch, focusedBefore);
      _closeRequestTarget.value = closeTarget;
      _interceptsBack.value = closeTarget != 0 || handlesBack;
      _syncColorScheme();
      if (isDisposed) return;
      _settleOverlayFocus(effectiveBefore);
      if (isDisposed) return;
      if (_focusedNode.value != 0 && !withTree((t) => t.s.isFocusable(_focusedNode.value))) {
        _setFocusedNode(0);
      }
      _scrollPaging.syncAfterFrame();
      _reconcileSelectionOnFrame();
    } finally {
      _absorbDepth--;
      if (_absorbDepth == 0) {
        if (!isDisposed) _scrollPaging.flushDeferredDragSettle();
        if (_needsNotify) { _needsNotify = false; if (!isDisposed) notifyListeners(); }
      }
    }
  }

  /// Forwards embedding-host props to the attached app (`set_props`); `true` (and a scheduled
  /// tick) when the app re-renders, `false` when nothing changed or the app takes no props.
  bool setProps(Map<String, Object?> props) {
    try {
      if (!session.setProps(props)) return false;
    } on RuntimeException catch (e) {
      if (e.status == NvRuntimeStatus.unsupported) return false;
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

  /// Reports the gesture settings the core pointer stage uses (no-op when unchanged).
  void setGestureSettings({required double touchSlop}) {
    if (touchSlop == _touchSlop) return;
    session.setGestureSettings(
      touchSlopDp: touchSlop, mouseDragSlopPx: NvGesturePolicy.mouseDragSlopPx.toDouble(),
      longPressMs: NvGesturePolicy.longPressMs, doubleTapMs: NvGesturePolicy.doubleTapMs,
      minFlingDpS: NvGesturePolicy.minFlingDpS.toDouble(), maxPointers: NvGesturePolicy.maxActivePointers,
    );
    _touchSlop = touchSlop;
  }

  bool? _reducedMotion;
  /// Forwards live `prefers-reduced-motion` (`MediaQuery.disableAnimations`). No-op when unchanged.
  void setReducedMotion(bool reduced) {
    if (isDisposed || reduced == _reducedMotion) return;
    session.setReducedMotion(reduced);
    _reducedMotion = reduced;
    scheduleTick();
  }

  /// Dispatches [events] in order and schedules the follow-up tick.
  void dispatch(List<RuntimeEvent> events) {
    _tryDispatch(events);
  }

  bool _tryDispatch(List<RuntimeEvent> events) {
    if (events.isEmpty || isDisposed) return false;
    try {
      session.dispatchEvents(events);
    } on Exception catch (e, st) {
      _report(e, st);
      return false;
    }
    final listener = onEvent;
    if (listener != null) events.forEach(listener);
    scheduleTick();
    return true;
  }

  /// Dispatches one raw pointer sample to the core pointer stage and schedules the follow-up tick.
  /// Returns the `NV_POINTER_OUTCOME_*` bits (`0` when disposed or failed).
  int dispatchPointer(RuntimeEvent sample) {
    if (isDisposed) return 0;
    if (!sample.isScrub) _scrollPaging.onPointerSample(sample);
    final int outcome;
    try {
      outcome = session.dispatchEventsEx([sample]).pointerOutcome;
    } on Exception catch (e, st) {
      _report(e, st);
      return 0;
    }
    performScrubHaptics(outcome);
    onEvent?.call(sample);
    scheduleTick();
    return outcome;
  }

  /// Routes a wheel or trackpad pan-zoom scroll delta through the core scroll chain
  /// (`apply_scroll_chain` + `ScrollEvent::Scroll`), returning `true` when any container consumed
  /// the delta.
  bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) {
    if (isDisposed || nodeId == 0) return false;
    final ts = timestampUs != 0 ? timestampUs : _nowUs();
    _scrollPaging.beforeWheel();
    final outcome = dispatchPointer(RuntimeEvent.wheel(nodeId, delta.dx, delta.dy, timestampUs: ts));
    final consumed = (outcome & nvPointerOutcomeConsumed) != 0;
    if (consumed) _prepareWheelLookahead(nodeId, delta, ts);
    _scrollPaging.afterWheel(nodeId, consumed: consumed);
    return consumed;
  }

  /// Raw `NodeId` of the deepest scroll container under [point], or `null`.
  int? scrollableAt(Offset point) => withTree((t) {
        final i = t.deepestAt(point, t.isScrollContainer, walk: _walk);
        return i == null ? null : t.s.nodeId(i);
      });

  /// The runtime's `close_target` scene fact of the latest published frame: the overlay an
  /// unconsumed `Escape` / `GoBack` key down closes (`0`: none).
  ValueListenable<int> get closeRequestTarget => _closeRequestTarget;
  final ValueNotifier<int> _closeRequestTarget = ValueNotifier<int>(0);

  /// Whether system Back goes to the runtime first ([PopScope.canPop]): an overlay owns it, or the
  /// app handles it (the `back_handler` fact, for example a router with an entry to go back to).
  ValueListenable<bool> get interceptsBack => _interceptsBack;
  final ValueNotifier<bool> _interceptsBack = ValueNotifier<bool>(false);

  /// The focused node (raw `NodeId`), `0` when none. The canvas owns focus: a primary press or Tab
  /// moves it and the runtime hears it as `Focus` / `Blur`. Interactive overlays observe
  /// [focusedNode] to keep native focus synchronized.
  ValueListenable<int> get focusedNode => _focusedNode;
  final ValueNotifier<int> _focusedNode = ValueNotifier<int>(0);
  int get focusedNodeId => _focusedNode.value;
  final NvOverlayFocusCoordinator _overlayFocus = NvOverlayFocusCoordinator();
  int _absorbDepth = 0;
  bool _needsNotify = false;

  void _resetOverlayFocus() { _overlayFocus.reset(); _scrollPaging.reset(); }

  void _setFocusedNode(int next) {
    final prev = _focusedNode.value;
    if (next == prev || isDisposed) {
      return;
    }
    _focusedNode.value = next;
    final ts = _nowUs();
    dispatch([
      if (prev != 0) RuntimeEvent.focus(prev, focused: false, timestampUs: ts),
      if (next != 0) RuntimeEvent.focus(next, timestampUs: ts),
    ]);
  }

  ({int target, int flags})? _focusTraverseFirst() {
    try {
      return session.focusTraverse(0, nvFocusDirFirst, flags: nvFocusTraverseScrollIntoView);
    } on RuntimeException catch (e, st) {
      _report(e, st);
      return null;
    }
  }

  void _settleOverlayFocus(int focusedBefore) => _overlayFocus.settle(
        focusedBefore: focusedBefore,
        isDisposed: () => isDisposed,
        focusedNode: () => _focusedNode.value,
        setFocusedNode: _setFocusedNode,
        withTree: withTree,
        focusTraverseFirst: _focusTraverseFirst,
        tickOnScroll: tick,
      );

  /// Reports an interactive overlay widget's focus transition to the runtime (`Focus` / `Blur`)
  /// and keeps [focusedNodeId] synchronized so close-request keys target it.
  void reportFocus(int nodeId, {required bool focused}) {
    if (isDisposed || nodeId == 0) {
      return;
    }
    final prev = _focusedNode.value;
    final ts = _nowUs();
    if (focused) {
      _focusedNode.value = nodeId;
      dispatch([
        if (prev != 0 && prev != nodeId) RuntimeEvent.focus(prev, focused: false, timestampUs: ts),
        RuntimeEvent.focus(nodeId, focused: true, timestampUs: ts),
      ]);
      return;
    }
    if (prev != nodeId) {
      return;
    }
    _focusedNode.value = 0;
    dispatch([RuntimeEvent.focus(nodeId, focused: false, timestampUs: ts)]);
  }

  /// Moves focus for a primary press on raw press hit [hit] ([pressHit]; `0`: nothing hit) by the
  /// engine's press-focus rule ([PressFocus.pressFocusTarget]), sending `Blur` / `Focus` on a change.
  void focusOnPress(int hit) {
    if (isDisposed) {
      return;
    }
    final current = focusedNodeId;
    final next = hit == 0 ? 0 : withTree((t) => t.s.pressFocusTarget(hit, current));
    _setFocusedNode(next);
  }

  final CloseKeyPress _closeKeys = CloseKeyPress();

  /// Forwards a DOWN ([down]; [repeat] for auto-repeat) or UP of close-request key [key] (`Escape`,
  /// `GoBack`) as a plain key to the focused node, else the root, so a focused widget that
  /// handles it sees it first; the runtime turns an unconsumed first DOWN into the overlay's
  /// `close` ([INV:close-request-single-path]: hosts never send `close` for these keys). Returns
  /// whether the host consumes the event: decided on the press's first DOWN from
  /// [closeRequestTarget] and the runtime's answer, and kept for its repeats and UP
  /// ([CloseKeyPress]); otherwise the platform keeps its default (pop the route).
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) {
    if (isDisposed) return false;
    final up = down ? 0 : _closeKeys.up(key);
    if (!down && up & closeKeyUpForward == 0) return false; // an UP without a recorded DOWN is dropped
    final target = focusedNodeId, closeTarget = _closeRequestTarget.value;
    final appConsumed = _sendKey(RuntimeEvent.key(down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp,
        target != 0 ? target : rootNodeId, key, code,
        modifiers: repeat ? nvEventFlagModRepeat : 0, timestampUs: _nowUs()));
    if (!down) return up & closeKeyUpConsumed != 0;
    return _closeKeys.down(key, repeat: repeat, closeTarget: closeTarget, appConsumed: appConsumed);
  }

  /// Sends a key event; returns raw `nvInputDisposition*` bits.
  int _sendKeyDisposition(RuntimeEvent ev) {
    final int disposition;
    try {
      disposition = session.dispatchEventsEx([ev]).disposition;
    } on Exception catch (e, st) {
      _report(e, st);
      return nvInputDispositionPassThrough;
    }
    onEvent?.call(ev);
    scheduleTick();
    return disposition & nvInputDispositionMask;
  }

  bool _sendKey(RuntimeEvent ev) => _sendKeyDisposition(ev) != nvInputDispositionPassThrough;

  /// Returns `true` when [disposition] is `nvInputDispositionConsumedPreventDefault`.
  bool isKeyDefaultPrevented(int disposition) =>
      (disposition & nvInputDispositionMask) == nvInputDispositionConsumedPreventDefault;

  /// Forwards a general hardware key DOWN or UP and returns raw `nvInputDisposition*` bits.
  int forwardKeyDisposition(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0, int? nodeId}) {
    if (isDisposed) return nvInputDispositionPassThrough;
    final target = nodeId ?? focusedNodeId;
    final flags = target != 0 ? withTree((t) {
      final i = t.s.indexOf(target), r = i < 0 ? -1 : t.s.rowOf(t.interaction, i);
      final inText = r >= 0 && t.interaction!.boolean(r, InteractionTable.capturesTextKeys);
      return (inText: inText, inInteractive: down && !composing && !inText && nvIsInteractiveActivationNode(t.s, t.interaction, target));
    }) : (inText: false, inInteractive: false);
    return _sendKeyDisposition(RuntimeEvent.key(
      down ? NvInteractionEvent.keyDown : NvInteractionEvent.keyUp, target != 0 ? target : rootNodeId, key, code,
      modifiers: modifiers, keyCode: keyCode, composing: composing, inTextInput: flags.inText, inInteractiveControl: flags.inInteractive, timestampUs: _nowUs(),
    ));
  }

  /// Forwards a general hardware key DOWN or UP; returns `true` when the runtime consumed it.
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) =>
      forwardKeyDisposition(key, code, down: down, modifiers: modifiers, composing: composing, keyCode: keyCode) != nvInputDispositionPassThrough;
  /// Dispatches `InteractionEvent::Paste` to [nodeId] (or focused node/root) returning raw `nvInputDisposition*`.
  int forwardPasteDisposition({String? text, String? html, int modifiers = 0, int? nodeId}) => isDisposed
      ? nvInputDispositionPassThrough
      : _sendKeyDisposition(RuntimeEvent.paste((nodeId ?? focusedNodeId) != 0 ? (nodeId ?? focusedNodeId) : rootNodeId, text: text, html: html, modifiers: modifiers, timestampUs: _nowUs()));

  /// One whole press of [key] (DOWN then UP), for platform actions without key events (system
  /// Back); returns whether it is consumed.
  bool forwardCloseKeyPress(String key, {String code = ''}) {
    final consumed = forwardCloseKey(key, code: code, down: true);
    forwardCloseKey(key, code: code, down: false);
    return consumed;
  }

  /// Advances focus via the runtime's unified `FocusTraversalPolicy` (`nvFocusDirNext` / `nvFocusDirPrev`).
  bool traverseFocus({required bool reverse, int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView}) {
    if (isDisposed) return false;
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
    if (next == 0) {
      if (!trapped) {
        _setFocusedNode(0);
      }
      return trapped;
    }
    _setFocusedNode(next);
    return true;
  }

  /// The press hit at [point]: the runtime's deepest painted node (raw `NodeId`, `0`: nothing
  /// painted; `hit_test_painted`, which honors `pointer-events`, `visibility`, transforms, clips
  /// and paragraph runs), hit-tested once per primary press for [focusOnPress] (the core pointer
  /// stage runs the top-layer press itself). `null` when unknown (disposed, or the runtime could
  /// not answer): the press then keeps focus where it is.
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

  /// `true` when [point] lands on a modal or scrim backdrop that blocks background scrolling.
  bool isBlockedByModalBackdrop(Offset point) => !isDisposed && withTree((t) => t.isBlockedByModalBackdrop(point, walk: _walk));

  /// Runs [read] over the current published frame (not re-entrant; never across a tick).
  T withTree<T>(T Function(NvSceneTree tree) read) =>
      session.withScene((s) => read(NvSceneTree(s, resources: resources, boxShapes: session.boxShapes)));

  void _cancelDeferredTick() { _deferredTickTimer?.cancel(); _deferredTickTimer = null; }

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
    if (_tickScheduled || isDisposed || _awaitingHostLeaves) return;
    _cancelDeferredTick();
    _tickScheduled = true;
    _frameCallbackId = SchedulerBinding.instance.scheduleFrameCallback(_onFrame);
    SchedulerBinding.instance.scheduleFrame();
  }

  /// Broadcasts OS memory pressure to the runtime's `MemoryPressureHub` (`null` when disposed) and
  /// drops the cached measurer painters on [NvMemoryPressureLevel.background] and above.
  MemoryTrimReport? notifyMemoryPressure(NvMemoryPressureLevel level) {
    if (isDisposed) return null;
    if (level.code >= NvMemoryPressureLevel.background.code) _paragraphs.trim();
    try {
      return session.notifyMemoryPressure(level);
    } on RuntimeException catch (e, st) {
      _report(e, st);
      return null;
    }
  }

  /// Ticks the runtime now via `tickEx`; `true` when a new frame was published.
  bool tick([double dtSeconds = 0]) {
    if (isDisposed) return false;
    final TickOutcome outcome;
    try { outcome = session.tickEx(dtSeconds, _clock.elapsedMilliseconds); }
    on RuntimeException catch (e, st) { _lastTickDemand = nvTickDemandIdle; _cancelDeferredTick(); _report(e, st); return false; }
    applyTickDemand(outcome.demand, outcome.nextTickMs);
    var emitted = const <RuntimeEvent>[];
    try { emitted = session.drainEmittedEvents(); } on Exception catch (e, st) { _report(e, st); }
    try {
      if (onAppEvent case final listener?) {
        for (final event in emitted) { if (isDisposed) break; listener(event); }
      }
    } finally {
      if (outcome.changed && !isDisposed) { _absorbFrame(_focusedNode.value); }
      else if (!isDisposed) { _scrollPaging.finishTick(frameChanged: false); }
    }
    return outcome.changed && !isDisposed;
  }

  void _onFrame(Duration timestamp) {
    _frameCallbackId = null; _tickScheduled = false;
    final last = _lastFrame;
    _lastDelta = last == null ? 0 : ((timestamp - last).inMicroseconds / 1e6).clamp(0.0, maxFrameDelta);
    tick(_lastDelta);
    _lastFrame = _lastTickDemand == nvTickDemandNextFrame ? timestamp : null;
  }

  void _report(Exception e, StackTrace st) {
    lastError = e; FlutterError.reportError(FlutterErrorDetails(exception: e, stack: st, library: 'nativeview_flutter'));
  }
  @override
  void dispose() {
    if (_frameCallbackId case final id?) { SchedulerBinding.instance.cancelFrameCallbackWithId(id); _frameCallbackId = null; }
    _tickScheduled = false; _scrollPaging.reset(); _cancelDeferredTick();
    _leafMeasurerState[this]?.clear(); _disposeSelection();
    session.dispose(); _paragraphs.trim(); _closeRequestTarget.dispose(); _interceptsBack.dispose(); _focusedNode.dispose();
    super.dispose();
  }
}

final Expando<void Function()> _canvasNotifiers = Expando<void Function()>('NvCanvasController.notify');
void nvRegisterCanvasNotifier(NvCanvasController c, void Function() notify) => _canvasNotifiers[c] = notify;
final Expando<bool Function(List<RuntimeEvent>)> _tryDispatchers = Expando<bool Function(List<RuntimeEvent>)>('NvCanvasController.tryDispatch');
/// Delivery-aware dispatch helper (`true` iff delivered) that never breaks `implements NvCanvasController` fakes.
extension NvCanvasControllerTryDispatch on NvCanvasController {
  bool tryDispatch(List<RuntimeEvent> events) {
    if (_tryDispatchers[this] case final fn?) return fn(events);
    if (events.isEmpty || isDisposed) return false;
    dispatch(events);
    return true;
  }
}
