part of 'canvas_view.dart';

class _NvCanvasSurface extends LeafRenderObjectWidget {
  const _NvCanvasSurface({
    super.key,
    required this.controller,
    this.backgroundColor,
    this.painter,
    this.tablePainters,
    this.layerPainters,
    this.suppressedOverlayNodes,
    this.chromeOwnedOverlayNodes,
    this.nativePointerOverlayNodes,
    required this.focusNode,
  });

  final NvCanvasController controller;
  final Color? backgroundColor;
  final NvScenePainter? painter;
  final List<NvTablePainter>? tablePainters;
  final List<NvTableLayerPainter>? layerPainters;
  final Set<int>? suppressedOverlayNodes, chromeOwnedOverlayNodes, nativePointerOverlayNodes;
  final FocusNode focusNode;

  static double _touchSlop(BuildContext context) =>
      MediaQuery.maybeGestureSettingsOf(context)?.touchSlop ?? NvGesturePolicy.touchSlopDp.toDouble();

  void _syncMotion(BuildContext context) {
    final reduced = MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    controller.setReducedMotion(reduced);
    final leaves = painter?.tablePainters ?? tablePainters;
    if (leaves != null) {
      for (final leaf in leaves) {
        leaf.setReducedMotion(reduced);
      }
    }
  }

  @override
  RenderNvCanvas createRenderObject(BuildContext context) {
    _syncMotion(context);
    return RenderNvCanvas(
      controller: controller,
      devicePixelRatio: MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
      touchSlop: _touchSlop(context),
      backgroundColor: backgroundColor,
      painter: painter,
      tablePainters: tablePainters,
      layerPainters: layerPainters,
      suppressedOverlayNodes: suppressedOverlayNodes,
      chromeOwnedOverlayNodes: chromeOwnedOverlayNodes,
      nativePointerOverlayNodes: nativePointerOverlayNodes,
      focusNode: focusNode,
    );
  }

  @override
  void updateRenderObject(BuildContext context, RenderNvCanvas renderObject) {
    _syncMotion(context);
    renderObject
      ..controller = controller
      ..devicePixelRatio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1
      ..touchSlop = _touchSlop(context)
      ..backgroundColor = backgroundColor
      ..suppressedOverlayNodes = suppressedOverlayNodes
      ..chromeOwnedOverlayNodes = chromeOwnedOverlayNodes
      ..nativePointerOverlayNodes = nativePointerOverlayNodes
      ..configurePainter(painter: painter, tablePainters: tablePainters, layerPainters: layerPainters)
      ..focusNode = focusNode;
  }
}

extension _RenderNvCanvasNativePointerYield on RenderNvCanvas {
  /// Records that a mounted overlay `Listener` already handled light-dismiss for this synchronous
  /// `PointerDownEvent` so [RenderNvCanvas] never dispatches a duplicate `"close"`.
  void noteOverlayLightDismiss(int pointer, Duration timeStamp) {
    _lastOverlayDismissPointer = pointer;
    _lastOverlayDismissTime = timeStamp;
  }

  /// Returns `true` when raw pointer-down on [event] should yield to a mounted native control
  /// overlay (`ownsNativePointer == true`), preserving open modal barriers and light-dismissing
  /// non-modal popovers on primary press.
  bool _shouldYieldNativePointer(PointerDownEvent event, int button) {
    final owned = _nativePointerOverlayNodes;
    if (owned == null || owned.isEmpty || _controller.isDisposed) return false;
    final p = event.localPosition;
    final hit = _controller.pressHit(p);
    if (hit == null || hit == 0 || !owned.contains(hit)) return false;
    final closes = <int>[];
    final decision = _controller.withTree((t) {
      final ov = t.s.overlays;
      if (ov.count == 0) return (yield: true, isLightDismiss: false);
      final res = ov.pressOutcome(p.dx, p.dy, hit, dismiss: closes.add);
      if (res.kind == OverlayPressKind.blockedByModal || res.modalBarrier) {
        return (yield: false, isLightDismiss: false);
      }
      return (yield: true, isLightDismiss: res.kind == OverlayPressKind.lightDismiss);
    });
    if (!decision.yield) return false;
    final alreadyLightDismissed =
        _lastOverlayDismissPointer == event.pointer && _lastOverlayDismissTime == event.timeStamp;
    if (!alreadyLightDismissed && decision.isLightDismiss && button == 0 && closes.isNotEmpty) {
      final ts = event.timeStamp.inMicroseconds;
      _controller.dispatch(<RuntimeEvent>[
        for (final id in closes) RuntimeEvent.custom(id, 'close', flags: nvEventFlagNoBubble, timestampUs: ts),
      ]);
    }
    return true;
  }
}

/// The canvas's member of Flutter's gesture arena: every contact on the canvas is forwarded to
/// the core pointer stage as raw samples (hit testing, capture, `:hover` / `:active`, `Press`,
/// slop, touch scroll drags, long press: all decided by the core gesture arena). It accepts
/// eagerly once the core keeps the stream (an NV node claimed it, or a core gesture took it
/// over), so an enclosing Flutter scrollable never steals an NV slider or NV scroll; losing to
/// one sends the core a `pointerCancel`.
final class _NvArenaMember extends OneSequenceGestureRecognizer {
  _NvArenaMember(this._canvas);

  final RenderNvCanvas _canvas;

  /// Button code (`0` primary, `1` middle, `2` secondary) and device of each tracked contact's
  /// down: an up reports no button, and the core needs it to tell a secondary release from a
  /// primary one.
  final Map<int, (int, PointerDeviceKind)> _tracked = <int, (int, PointerDeviceKind)>{};
  final Set<int> _accepted = <int>{};

  @override
  void addAllowedPointer(PointerDownEvent event) {
    final button = RenderNvCanvas._button(event.buttons);
    if (_canvas._shouldYieldNativePointer(event, button)) return;
    startTrackingPointer(event.pointer, event.transform);
    _tracked[event.pointer] = (button, event.kind);
    final outcome = _canvas._forward(event, NvInteractionEvent.pointerDown, button);
    _keep(event.pointer, outcome);
    final primary = button == 0 && (event.kind == PointerDeviceKind.mouse || _tracked.length == 1);
    if (primary && outcome & nvPointerOutcomeModalBarrier == 0) {
      _canvas._focusOnPress(event.localPosition);
    }
  }

  @override
  void handleEvent(PointerEvent event) {
    final button = _tracked[event.pointer]?.$1 ?? 0;
    switch (event) {
      case PointerMoveEvent():
        _keep(event.pointer, _canvas._forward(event, NvInteractionEvent.pointerMove, button));
      case PointerUpEvent():
        _canvas._forward(event, NvInteractionEvent.pointerUp, button);
        _end(event.pointer);
      case PointerCancelEvent():
        _canvas._forward(event, NvInteractionEvent.pointerCancel, button);
        _end(event.pointer);
      default:
    }
  }

  void _keep(int pointer, int outcome) {
    if (outcome & (nvPointerOutcomeClaimed | nvPointerOutcomeConsumed) != 0 && _accepted.add(pointer)) {
      resolvePointer(pointer, GestureDisposition.accepted);
    }
  }

  void _end(int pointer) {
    _tracked.remove(pointer);
    _accepted.remove(pointer);
    stopTrackingPointer(pointer);
  }

  @override
  void rejectGesture(int pointer) {
    // An enclosing Flutter recognizer won: the core cancels the contact (W3C `pointercancel`).
    if (_tracked[pointer] case (_, final kind)) {
      _canvas._cancel(pointer, kind);
      _end(pointer);
    }
  }

  /// Cancels every tracked contact in the core (controller swap, detach).
  void cancelAll() {
    for (final pointer in _tracked.keys.toList()) {
      rejectGesture(pointer);
    }
  }

  @override
  void didStopTrackingLastPointer(int pointer) {}

  @override
  String get debugDescription => 'nv canvas';
}
