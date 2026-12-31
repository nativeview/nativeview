part of 'canvas_view.dart';

/// Finds the press that ends what people edit, as in a browser ([FocusPress]), among the contacts on one canvas and on the
/// widgets over it.
final class _CanvasPressFocus {
  _CanvasPressFocus(this._canvas, double slop) : _press = FocusPress(slop: slop);

  final RenderNvCanvas _canvas;
  final FocusPress _press;

  /// What was under the mouse before the app answered the press.
  int? _underMouse;

  set slop(double value) => _press.slop = value;

  bool _isTap(PointerEvent e, NvInteractionEvent kind, Offset p) => _press.before(kind,
      id: e.pointer, pointerType: nvPointerTypeOf(e.kind), x: p.dx, y: p.dy, timestampUs: e.timeStamp.inMicroseconds);

  /// The app has not heard of [e] yet. A finger that lifts as a press moves the focus.
  void before(PointerEvent e, NvInteractionEvent kind, Offset p) {
    if (_isTap(e, kind, p)) {
      _move(_canvas._controller.pressHit(p));
    } else if (kind == NvInteractionEvent.pointerDown && nvPointerTypeOf(e.kind) == nvPointerTypeMouse) {
      _underMouse = _canvas._controller.pressHit(p);
    }
  }

  /// The core answered [e] with the `nvPointerOutcome*` bits [outcome].
  void after(PointerEvent e, NvInteractionEvent kind, int button, int outcome) {
    if (_press.after(kind, pointerType: nvPointerTypeOf(e.kind), button: button, outcome: outcome)) _move(_underMouse);
  }

  /// A Flutter widget gets [e] at [p] and the core does not. [isTheirs]: the widget focuses itself when people press it.
  void onWidget(PointerEvent e, Offset p, {bool isTheirs = false}) {
    final kind = switch (e) {
      PointerDownEvent() => NvInteractionEvent.pointerDown,
      PointerUpEvent() => NvInteractionEvent.pointerUp,
      PointerCancelEvent() => NvInteractionEvent.pointerCancel,
      _ => NvInteractionEvent.pointerMove,
    };
    if (isTheirs) {
      _isTap(e, kind, p); // still one of the fingers on the canvas
      return;
    }
    before(e, kind, p);
    after(e, kind, RenderNvCanvas._button(e.buttons), 0);
  }

  /// A mouse went down on a widget that may let it through to the canvas, which then has the answer of the app. All that the
  /// press hits hears of it before the routes of the pointer do.
  void onWidgetMouseDown(PointerDownEvent e, Offset p) {
    final router = GestureBinding.instance.pointerRouter;
    late final PointerRoute route;
    route = (_) {
      router.removeRoute(e.pointer, route);
      if (!_canvas._arena.isTracking(e.pointer)) onWidget(e, p);
    };
    router.addRoute(e.pointer, route);
  }

  /// Something else took the contact [pointer].
  void cancel(int pointer, PointerDeviceKind kind) =>
      _press.before(NvInteractionEvent.pointerCancel, id: pointer, pointerType: nvPointerTypeOf(kind), x: 0, y: 0, timestampUs: 0);

  void clear() => _press.clear();

  void _move(int? hit) {
    if (hit != null) _canvas.onFocusPress?.call(hit);
  }
}

extension on _NvCanvasViewState {
  /// A press on [hit] (`0`: nothing) moves the focus by the rule of the engine ([PressFocus]), and Flutter's focus follows.
  void _focusOnPress(int hit) {
    final c = widget.controller;
    if (c.isDisposed) return;
    // No node has this id: the answer to a press that leaves the focus where it is.
    const stays = -1;
    final (target, hasOverlay) = c.withTree((t) => (t.s.pressFocusTarget(hit, stays), t.s.overlays.count > 0));
    if (target == stays) {
      // Keys go to the app if nothing in the window has the focus.
      if (FocusManager.instance.primaryFocus case null || FocusScopeNode()) _focus.requestFocus();
      return;
    }
    widget.overlays?.forEach((overlay) => overlay.beforePressMovesFocus());
    // An overlay that this press closed gives the focus back to what opened it. That comes first.
    if (hasOverlay) c.tick();
    c.focusOnPress(hit);
    if (mounted && !_isFocusOwningOverlay(c.focusedNodeId)) _focus.requestFocus();
  }

  /// A contact on the widget of [entry] is one on the canvas, too. The core only hears of it if the widget lets it through.
  void _onWidgetPointer(NvCapturedOverlay entry, PointerEvent e) {
    final canvas = _surfaceKey.currentContext?.findRenderObject();
    final c = widget.controller;
    if (canvas is! RenderNvCanvas || c.isDisposed) return;
    final snap = entry.snapshot;
    final p = _surfacePoint(e.position, snap.rect.topLeft + e.localPosition);
    if (e is PointerDownEvent) {
      final hit = c.pressHit(p) ?? 0;
      if (!c.isHitWithinOverlay(hit, snap.nodeId) || c.isBlockedByModalBackdrop(p)) return;
      if (RenderNvCanvas._button(e.buttons) == 0) {
        canvas.noteOverlayLightDismiss(e.pointer, e.timeStamp);
        c.lightDismissOnOverlayPress(p, timestampUs: e.timeStamp.inMicroseconds, knownHit: hit);
      }
    }
    final isTheirs = entry.overlay.ownsKeyboardFocus;
    if (e is PointerDownEvent && !isTheirs && nvPointerTypeOf(e.kind) == nvPointerTypeMouse) {
      canvas._pressFocus.onWidgetMouseDown(e, p);
    } else {
      canvas._pressFocus.onWidget(e, p, isTheirs: isTheirs);
    }
  }
}
