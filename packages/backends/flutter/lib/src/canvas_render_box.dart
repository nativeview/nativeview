part of 'canvas_view.dart';

class RenderNvCanvas extends RenderBox implements MouseTrackerAnnotation {
  RenderNvCanvas({required NvCanvasController controller, double devicePixelRatio = 1, double? touchSlop, Color? backgroundColor, NvScenePainter? painter, List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters, Set<int>? suppressedOverlayNodes, Set<int>? chromeOwnedOverlayNodes, Set<int>? nativePointerOverlayNodes, this.focusNode})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.'),
        _controller = controller, _dpr = devicePixelRatio, _background = backgroundColor,
        _touchSlop = touchSlop ?? NvGesturePolicy.touchSlopDp.toDouble(),
        _suppressedOverlayNodes = suppressedOverlayNodes, _chromeOwnedOverlayNodes = chromeOwnedOverlayNodes,
        _nativePointerOverlayNodes = nativePointerOverlayNodes,
        _painter = painter ?? NvScenePainter(tablePainters: tablePainters, layerPainters: layerPainters),
        _ownsPainter = painter == null;

  NvCanvasController _controller;

  /// The device touch slop, reported to the core gesture arena (which alone decides tap vs
  /// drag).
  double _touchSlop;
  set touchSlop(double value) {
    if (value != _touchSlop) {
      _touchSlop = value;
      _reportGestureSettings();
    }
  }

  void _reportGestureSettings() {
    if (!_controller.isDisposed) {
      _controller.setGestureSettings(touchSlop: _touchSlop);
    }
  }
  double _dpr;
  Color? _background;
  Set<int>? _suppressedOverlayNodes, _chromeOwnedOverlayNodes, _nativePointerOverlayNodes;
  int? _lastOverlayDismissPointer;
  Duration? _lastOverlayDismissTime;

  /// Takes keyboard focus on every pointer down so `Escape` reaches the canvas.
  FocusNode? focusNode;

  /// Reused background fill (no per-paint `Paint`).
  final Paint _backgroundPaint = Paint();
  NvScenePainter _painter;
  bool _ownsPainter;
  final NvCanvasSemanticsAssembler _semantics = NvCanvasSemanticsAssembler();
  late final _NvArenaMember _arena = _NvArenaMember(this);

  /// Trackpad pan/zoom streams: the scroll container each pans, its pinch / rotation state.
  final NvPanZoomStreams _panZoom = NvPanZoomStreams();

  NvCanvasController get controller => _controller;
  set controller(NvCanvasController value) {
    if (identical(value, _controller)) return;
    if (attached) {
      _controller.removeListener(_onFrame);
      value.addListener(_onFrame);
    }
    _cancelInput();
    _controller = value;
    _reportGestureSettings();
    markNeedsLayout();
    markNeedsSemanticsUpdate();
  }

  set devicePixelRatio(double value) {
    if (value != _dpr) {
      _dpr = value;
      markNeedsLayout();
    }
  }

  /// Composited while layer painters are installed or the scene has a `backdrop-filter`: those
  /// paint through layers (`TextureLayer`, `BackdropFilterLayer`), which a raw canvas cannot carry.
  @override
  bool get alwaysNeedsCompositing => _painter.hasLayerPainters || _sceneHasBackdrop;

  bool _sceneHasBackdrop = false;

  NvScenePainter get painter => _painter;

  /// Trims painter text and table-painter caches for an OS memory pressure signal.
  void trimMemory(NvMemoryPressureLevel level) => _painter.trimMemory(level);

  /// Swaps in a caller-owned [value], or (with `null`) a painter this render object owns; a
  /// previously owned painter is disposed.
  set painter(NvScenePainter? value) => configurePainter(painter: value);

  static bool _sameIdentities<T>(List<T> a, List<T>? b) {
    final len = b?.length ?? 0;
    if (a.length != len) { return false; }
    for (var i = 0; i < len; i++) {
      if (!identical(a[i], b![i])) { return false; }
    }
    return true;
  }

  /// Atomically updates the active painter configuration; owned painters update [tablePainters] /
  /// [layerPainters] in place without discarding cached text layouts.
  void configurePainter({NvScenePainter? painter, List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters}) {
    assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.');
    final hadLayers = _painter.hasLayerPainters;
    if (painter == null && _ownsPainter) {
      if (_sameIdentities(_painter.tablePainters, tablePainters) && _sameIdentities(_painter.layerPainters, layerPainters)) return;
      final prevTables = _painter.tablePainters, prevLayers = _painter.layerPainters;
      if (attached) _bindRepaintsFor(prevTables, prevLayers, false);
      try {
        _painter.updatePainters(tablePainters: tablePainters, layerPainters: layerPainters);
      } catch (_) {
        if (attached) _bindRepaintsFor(prevTables, prevLayers, true);
        rethrow;
      }
      if (attached) _bindRepaintsFor(_painter.tablePainters, _painter.layerPainters, true);
    } else {
      if (painter != null && identical(painter, _painter)) return;
      final next = painter ?? NvScenePainter(tablePainters: tablePainters, layerPainters: layerPainters);
      if (attached) _bindRepaints(false);
      if (_ownsPainter) _painter.dispose();
      _painter = next;
      _ownsPainter = painter == null;
      if (attached) _bindRepaints(true);
    }
    if (_painter.hasLayerPainters != hadLayers) markNeedsCompositingBitsUpdate();
    markNeedsPaint();
    markNeedsSemanticsUpdate();
  }

  void _bindRepaints(bool listen) {
    listen ? _painter.repaint.addListener(markNeedsPaint) : _painter.repaint.removeListener(markNeedsPaint);
    _bindRepaintsFor(_painter.tablePainters, _painter.layerPainters, listen);
  }

  void _bindRepaintsFor(List<NvTablePainter> tables, List<NvTableLayerPainter> layers, bool listen) {
    void bind(Listenable? r) { if (r != null) listen ? r.addListener(markNeedsPaint) : r.removeListener(markNeedsPaint); }
    for (final p in tables) { bind(p.repaint); }
    for (final lp in layers) { bind(lp.repaint); }
  }

  set backgroundColor(Color? value) {
    if (value != _background) {
      _background = value;
      markNeedsPaint();
    }
  }

  set suppressedOverlayNodes(Set<int>? value) {
    if (sameIntSet(_suppressedOverlayNodes, value)) return;
    _suppressedOverlayNodes = value;
    markNeedsPaint();
    markNeedsSemanticsUpdate();
  }
  set chromeOwnedOverlayNodes(Set<int>? value) { if (!sameIntSet(_chromeOwnedOverlayNodes, value)) { _chromeOwnedOverlayNodes = value; markNeedsPaint(); } }
  set nativePointerOverlayNodes(Set<int>? value) { _nativePointerOverlayNodes = value; }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _controller.addListener(_onFrame);
    _reportGestureSettings();
    _bindRepaints(true);
  }

  /// Cancels every contact, trackpad stream and pending snap of the current controller.
  void _cancelInput() {
    _arena.cancelAll();
    _panZoom.cancelAll(_controller.isDisposed ? null : _controller.dispatchPointer);
    NvScrollPagingCoordinator.of(_controller)?.cancelPending();
  }

  @override
  void detach() {
    _bindRepaints(false);
    _controller.removeListener(_onFrame);
    _cancelInput();
    super.detach();
  }

  @override
  void dispose() {
    _arena.dispose();
    _semantics.clear();
    if (_ownsPainter) {
      _painter.dispose();
    }
    super.dispose();
  }

  void _onFrame() {
    final backdrop = !_controller.isDisposed && _controller.withTree((t) => NvScenePainter.hasBackdropFilter(t.s));
    if (backdrop != _sceneHasBackdrop) {
      _sceneHasBackdrop = backdrop;
      markNeedsCompositingBitsUpdate();
    }
    markNeedsPaint();
    markNeedsSemanticsUpdate();
  }

  @override
  bool get sizedByParent => true;

  /// Unbounded axes fall back to the smallest allowed size: the runtime lays out to the box it
  /// is given, so a canvas inside a scrollable must receive an explicit extent.
  @override
  Size computeDryLayout(BoxConstraints constraints) =>
      constraints.constrain(Size(constraints.hasBoundedWidth ? constraints.maxWidth : 0,
          constraints.hasBoundedHeight ? constraints.maxHeight : 0));

  @override
  void performLayout() {
    if (!_controller.isDisposed) {
      _controller.setViewport(size, _dpr);
    }
  }

  @override
  bool hitTestSelf(Offset position) => size.contains(position);

  /// Whether a press at [p] keeps focus on the node a focused overlay (`EditableText`) holds, by the
  /// engine's press-focus rule (`keep_focus_on_press`, e.g. a toolbar button): Flutter focus stays.
  bool _keepsOverlayFocus(NvCanvasController c, Offset p) {
    final node = focusNode;
    final current = c.focusedNodeId;
    if (node == null || !node.hasFocus || node.hasPrimaryFocus || current == 0) return false;
    final hit = c.pressHit(p) ?? 0;
    return hit != 0 && c.withTree((t) => t.s.pressFocusTarget(hit, current)) == current;
  }

  @override
  void handleEvent(PointerEvent event, BoxHitTestEntry entry) {
    final c = _controller;
    if (c.isDisposed) {
      return;
    }
    final p = event.localPosition;
    switch (event) {
      case PointerScrollEvent(:final scrollDelta):
        // Through the signal resolver: only the innermost scrollable (this canvas or an
        // enclosing Flutter scroll view) consumes one wheel event; core `apply_scroll_chain`
        // handles chaining, `Scroll::axes`, `OverscrollBehavior`, and `Scroll` events.
        final scroller = c.scrollableAt(p);
        if (scroller != null) {
          final ts = event.timeStamp.inMicroseconds;
          GestureBinding.instance.pointerSignalResolver
              .register(event, (_) => c.isDisposed ? null : c.dispatchWheel(scroller, scrollDelta, timestampUs: ts));
        } else if (c.isBlockedByModalBackdrop(p)) {
          GestureBinding.instance.pointerSignalResolver.register(event, (_) {});
        }
      case PointerPanZoomStartEvent() || PointerPanZoomUpdateEvent() || PointerPanZoomEndEvent():
        _panZoom.handle(event, c);  // trackpad two-finger scroll, pinch and rotation (desktop)
      case PointerDownEvent():
        if (!_keepsOverlayFocus(c, p)) focusNode?.requestFocus();
        _arena.addPointer(event);
      case PointerHoverEvent():
        // Hover-capable pointers move `:hover` in the core without a press.
        _forward(event, NvInteractionEvent.pointerMove, 0);
      default:
    }
  }

  /// Forwards OS sample [e] to the core pointer stage as an untargeted raw sample (the core
  /// runs the top-layer press, hit test, capture, pseudo-states and the gesture arena),
  /// returning the `NV_POINTER_OUTCOME_*` bits. The mouse is W3C pointer 1; touch / pen keep
  /// Flutter's contact id.
  int _forward(PointerEvent e, NvInteractionEvent kind, int button) {
    final c = _controller;
    if (c.isDisposed) {
      return 0;
    }
    final mouse = e.kind == PointerDeviceKind.mouse;
    final p = e.localPosition;
    final outcome = c.dispatchPointer(RuntimeEvent.pointerRaw(kind, p.dx, p.dy,
        pointerId: mouse ? 1 : e.pointer,
        button: button,
        pointerButtons: e.buttons,
        pointerType: nvPointerTypeOf(e.kind),
        pointerExt: mouse ? null : _ext(e),
        timestampUs: e.timeStamp.inMicroseconds));
    if (kind == NvInteractionEvent.pointerDown && button == 0 && (outcome & nvPointerOutcomeConsumed) == 0) {
      c.handleSelectionPointer(kind, p,
          timestampUs: e.timeStamp.inMicroseconds,
          isTouch: !mouse,
          shiftExtend: mouse && HardwareKeyboard.instance.isShiftPressed,
          devicePixelRatio: _dpr);
    } else if (kind == NvInteractionEvent.pointerMove && c.canvasSelection.isDragging) {
      c.handleSelectionPointer(kind, p, timestampUs: e.timeStamp.inMicroseconds, isTouch: !mouse, devicePixelRatio: _dpr);
    } else if ((kind == NvInteractionEvent.pointerUp || kind == NvInteractionEvent.pointerCancel) &&
        c.canvasSelection.isDragging) {
      c.handleSelectionPointer(kind, p, timestampUs: e.timeStamp.inMicroseconds, isTouch: !mouse, devicePixelRatio: _dpr);
    }
    return outcome;
  }

  /// Cancels contact [pointer] in the core: an enclosing Flutter recognizer took it.
  void _cancel(int pointer, PointerDeviceKind kind) {
    if (!_controller.isDisposed) {
      _controller.canvasSelection.endDrag();
      _controller.dispatchPointer(RuntimeEvent.pointerRaw(NvInteractionEvent.pointerCancel, 0, 0,
          pointerId: kind == PointerDeviceKind.mouse ? 1 : pointer, pointerType: nvPointerTypeOf(kind)));
    }
  }

  /// Press focus for a primary press the core did not stop at a modal: the engine's press-focus
  /// rule over the deepest painted node ([NvCanvasController.pressHit]).
  void _focusOnPress(Offset p) {
    if (_controller.pressHit(p) case final hit?) {
      _controller.focusOnPress(hit);
    }
  }

  @override
  MouseCursor get cursor => MouseCursor.defer;

  @override
  PointerEnterEventListener? get onEnter => null;

  /// The mouse left the canvas: the core drops `:hover` (a captured drag keeps its capture).
  @override
  PointerExitEventListener? get onExit => _onExit;
  late final PointerExitEventListener _onExit = (e) => _forward(e, NvInteractionEvent.pointerLeave, 0);

  @override
  bool get validForMouseTracker => attached;

  static PointerExt _ext(PointerEvent e) {
    final range = e.pressureMax - e.pressureMin;
    return PointerExt(
      pressure: range > 0 ? (e.pressure - e.pressureMin) / range : 0,
      width: e.radiusMajor * 2,
      height: e.radiusMinor * 2,
    );
  }

  static int _button(int buttons) => buttons & kSecondaryButton != 0 ? 2 : (buttons & kMiddleMouseButton != 0 ? 1 : 0);

  @override
  void paint(PaintingContext context, Offset offset) {
    _painter.liveSelectionResolver = _controller.liveSelectionSpanFor;
    context.pushClipRect(alwaysNeedsCompositing && needsCompositing, offset, Offset.zero & size, (ctx, off) {
      if (_background case final bg?) {
        ctx.canvas.drawRect(off & size, _backgroundPaint..color = bg);
      }
      if (_controller.isDisposed) {
        return;
      }
      _controller.withTree((tree) {
        _controller.reconcileSelectionInTree(tree);
        if (alwaysNeedsCompositing) {
          _painter.paintWithContext(ctx, tree, off, resources: _controller.resources, defaultFontFamily: _controller.defaultFontFamily, suppressedNodes: _suppressedOverlayNodes, chromeOwnedNodes: _chromeOwnedOverlayNodes, devicePixelRatio: _dpr);
        } else {
          _painter.paint(ctx.canvas, tree, off, resources: _controller.resources, defaultFontFamily: _controller.defaultFontFamily, suppressedNodes: _suppressedOverlayNodes, chromeOwnedNodes: _chromeOwnedOverlayNodes, devicePixelRatio: _dpr);
        }
      });
    });
  }

  @override
  void describeSemanticsConfiguration(SemanticsConfiguration config) {
    super.describeSemanticsConfiguration(config);
    config
      ..isSemanticBoundary = true
      ..explicitChildNodes = true;
  }

  @override
  void clearSemantics() {
    _semantics.clear();
    super.clearSemantics();
  }

  @override
  void assembleSemanticsNode(SemanticsNode node, SemanticsConfiguration config, Iterable<SemanticsNode> children) {
    final c = _controller;
    final built = c.isDisposed
        ? const <SemanticsNode>[]
        : c.withTree((tree) => _semantics.build(tree, Offset.zero & size,
              (id, center) => c.dispatch([RuntimeEvent.press(id, center.dx, center.dy)]),
              tablePainters: _painter.tablePainters,
              skipNodeIds: _suppressedOverlayNodes));
    node.updateWith(config: config, childrenInInversePaintOrder: [...children, ...built.reversed]);
  }
}
