/// Zero-PlatformView Flutter host widget: one [RenderBox] that lays the runtime surface out at its
/// size, paints the published scene with [NvScenePainter], turns pointers into runtime input
/// (press, pointer down/move/up, drag and wheel scrolling, top-layer light dismiss), forwards the
/// close-request keys (`Escape`, system Back as `GoBack`), and exposes live semantics.
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_semantics.dart';
import 'nv_canvas_controller.dart';
import 'scene_painter.dart';
import 'scene_tree.dart';
import 'table_overlay.dart';

class NvCanvasView extends StatefulWidget {
  const NvCanvasView({super.key, required this.controller, this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.overlays, this.autofocus = false})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.');

  final NvCanvasController controller;
  final Color? backgroundColor;
  /// Caller-owned painter (caller must call [NvScenePainter.dispose]); mutually exclusive with
  /// [tablePainters] / [layerPainters].
  final NvScenePainter? painter;
  /// Module table / layer painters installed on the view-owned [NvScenePainter] (auto-disposed).
  final List<NvTablePainter>? tablePainters;
  final List<NvTableLayerPainter>? layerPainters;
  /// Pluggable interactive Flutter widget overlays mounted over the canvas for matching tables.
  final List<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays;
  /// Takes keyboard focus on first build (a press on the canvas always takes it).
  final bool autofocus;

  @override
  State<NvCanvasView> createState() => _NvCanvasViewState();
}

/// Close requests ([INV:close-request-single-path]): `Escape` and system Back are forwarded as
/// plain key DOWN + UP to the focused node and the runtime closes the overlay that owns them; the
/// host only answers the platform's synchronous "consumed?" question from
/// [NvCanvasController.closeRequestTarget] (Back pops the route iff no open overlay owns the
/// request).
class _NvCanvasViewState extends State<NvCanvasView> with WidgetsBindingObserver {
  final FocusNode _focus = FocusNode(debugLabel: 'NvCanvasView');
  final GlobalKey _surfaceKey = GlobalKey();
  final NvTreeWalk _overlayWalk = NvTreeWalk();
  NvOverlayCapture _captured = NvOverlayCapture.empty;
  bool _listening = false;
  bool _inBackground = false;

  bool get _hasOverlays => widget.overlays != null && widget.overlays!.isNotEmpty;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _syncOverlayListener(null);
    _captureOverlays();
  }

  void _dispatchMemoryPressure(NvMemoryPressureLevel level) {
    widget.controller.notifyMemoryPressure(level);
    final ro = _surfaceKey.currentContext?.findRenderObject();
    if (ro is RenderNvCanvas) {
      ro.trimMemory(level);
    } else {
      widget.painter?.trimMemory(level);
    }
  }

  @override
  void didHaveMemoryPressure() {
    _dispatchMemoryPressure(NvMemoryPressureLevel.critical);
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused || state == AppLifecycleState.hidden) {
      if (!_inBackground) {
        _inBackground = true;
        _dispatchMemoryPressure(NvMemoryPressureLevel.background);
      }
    } else if (state == AppLifecycleState.resumed) {
      _inBackground = false;
    }
  }

  @override
  void didUpdateWidget(covariant NvCanvasView oldWidget) {
    super.didUpdateWidget(oldWidget);
    _syncOverlayListener(oldWidget.controller);
    _captureOverlays();
  }

  void _syncOverlayListener(NvCanvasController? previous) {
    final want = _hasOverlays;
    if (_listening && (previous != null && !identical(previous, widget.controller) || !want)) {
      (previous ?? widget.controller).removeListener(_onOverlayFrame);
      _listening = false;
    }
    if (want && !_listening) {
      widget.controller.addListener(_onOverlayFrame);
      _listening = true;
    }
  }

  void _captureOverlays() {
    final overlays = widget.overlays;
    if (overlays == null || overlays.isEmpty || widget.controller.isDisposed) {
      _captured = NvOverlayCapture.empty;
      return;
    }
    _captured = widget.controller.withTree(
      (tree) => captureTableOverlays(tree, overlays, defaultFontFamily: widget.controller.defaultFontFamily, walk: _overlayWalk),
    );
  }

  void _onOverlayFrame() {
    if (!mounted) return;
    final prev = _captured;
    _captureOverlays();
    if (!prev.sameAs(_captured)) setState(() {});
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    if (_listening) {
      widget.controller.removeListener(_onOverlayFrame);
      _listening = false;
    }
    _focus.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final c = widget.controller;
    if (event.logicalKey == LogicalKeyboardKey.tab && event is! KeyUpEvent) {
      final kb = HardwareKeyboard.instance;
      if (kb.isControlPressed || kb.isAltPressed || kb.isMetaPressed) {
        return KeyEventResult.ignored;
      }
      final handled = c.traverseFocus(
        reverse: kb.isShiftPressed,
        flags: nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
      );
      return handled ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    if (event.logicalKey != LogicalKeyboardKey.escape) {
      return KeyEventResult.ignored;
    }
    final consumed = c.forwardCloseKey(closeKeyEscape,
        code: 'Escape', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
    return consumed ? KeyEventResult.handled : KeyEventResult.ignored;
  }

  Widget _buildSurfaceWithOverlays(BuildContext context, NvCanvasController c) {
    final surface = _NvCanvasSurface(
      key: _surfaceKey,
      controller: c,
      backgroundColor: widget.backgroundColor,
      painter: widget.painter,
      tablePainters: widget.tablePainters,
      layerPainters: widget.layerPainters,
      suppressedOverlayNodes: _captured.suppressedNodeIds.isEmpty ? null : _captured.suppressedNodeIds,
      focusNode: _focus,
    );
    if (!_hasOverlays) return surface;
    final epoch = _captured.sceneEpoch;
    return Stack(
      fit: StackFit.expand,
      clipBehavior: Clip.hardEdge,
      children: <Widget>[
        surface,
        for (final entry in _captured.entries) _buildPositionedOverlay(context, c, epoch, entry),
      ],
    );
  }

  Widget _buildPositionedOverlay(BuildContext context, NvCanvasController c, int epoch, NvCapturedOverlay entry) {
    final snap = entry.snapshot;
    final key = ValueKey<(Key64, int, int)>((entry.overlay.tableKey, epoch, snap.nodeId));
    final built = entry.overlay.buildErased(context, c, snap);
    final clip = snap.clipRect;
    if (clip == null) return Positioned.fromRect(key: key, rect: snap.rect, child: built);
    return Positioned.fromRect(
      key: key,
      rect: clip,
      child: ClipRect(
        child: Stack(
          fit: StackFit.expand,
          clipBehavior: Clip.hardEdge,
          children: <Widget>[Positioned.fromRect(rect: snap.rect.shift(-clip.topLeft), child: built)],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    return ValueListenableBuilder<int>(
      valueListenable: c.closeRequestTarget,
      builder: (context, target, child) => PopScope<Object?>(
        canPop: target == 0,
        onPopInvokedWithResult: (didPop, _) {
          if (!didPop) {
            c.forwardCloseKeyPress(closeKeyGoBack, code: 'BrowserBack');
          }
        },
        child: child!,
      ),
      child: Focus(
        focusNode: _focus,
        autofocus: widget.autofocus,
        includeSemantics: false,
        onKeyEvent: _onKey,
        child: _buildSurfaceWithOverlays(context, c),
      ),
    );
  }
}

class _NvCanvasSurface extends LeafRenderObjectWidget {
  const _NvCanvasSurface({super.key, required this.controller, this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.suppressedOverlayNodes, required this.focusNode});

  final NvCanvasController controller;
  final Color? backgroundColor;
  final NvScenePainter? painter;
  final List<NvTablePainter>? tablePainters;
  final List<NvTableLayerPainter>? layerPainters;
  final Set<int>? suppressedOverlayNodes;
  final FocusNode focusNode;

  /// The device touch slop Flutter reports, else the shared policy default.
  static double _touchSlop(BuildContext context) =>
      MediaQuery.maybeGestureSettingsOf(context)?.touchSlop ?? NvGesturePolicy.touchSlopDp.toDouble();

  @override
  RenderNvCanvas createRenderObject(BuildContext context) => RenderNvCanvas(
        controller: controller, devicePixelRatio: MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
        touchSlop: _touchSlop(context),
        backgroundColor: backgroundColor, painter: painter, tablePainters: tablePainters,
        layerPainters: layerPainters, suppressedOverlayNodes: suppressedOverlayNodes, focusNode: focusNode,
      );

  @override
  void updateRenderObject(BuildContext context, RenderNvCanvas renderObject) {
    renderObject
      ..controller = controller
      ..devicePixelRatio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1
      ..touchSlop = _touchSlop(context)
      ..backgroundColor = backgroundColor
      ..suppressedOverlayNodes = suppressedOverlayNodes
      ..configurePainter(painter: painter, tablePainters: tablePainters, layerPainters: layerPainters)
      ..focusNode = focusNode;
  }
}

final class _Gesture {
  _Gesture(this.target, this.scroller, this.start, this.kind, {this.primary = false, this.isPrimary = false});

  final int? target;
  final int? scroller;
  final Offset start;
  final PointerDeviceKind kind;

  /// W3C `isPrimary`: a mouse, or the first active contact of its device kind (touch, pen).
  final bool isPrimary;
  bool get mouse => kind == PointerDeviceKind.mouse;

  /// Started as a primary press: only it ends in a `Press` (a click is button 0 only).
  final bool primary;
  bool dragging = false;
}

class RenderNvCanvas extends RenderBox {
  RenderNvCanvas({required NvCanvasController controller, double devicePixelRatio = 1, double? touchSlop, Color? backgroundColor, NvScenePainter? painter, List<NvTablePainter>? tablePainters, List<NvTableLayerPainter>? layerPainters, Set<int>? suppressedOverlayNodes, this.focusNode})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.'),
        _controller = controller, _dpr = devicePixelRatio, _background = backgroundColor,
        _touchSlop = touchSlop ?? NvGesturePolicy.touchSlopDp.toDouble(),
        _suppressedOverlayNodes = suppressedOverlayNodes,
        _painter = painter ?? NvScenePainter(tablePainters: tablePainters, layerPainters: layerPainters),
        _ownsPainter = painter == null;

  NvCanvasController _controller;

  /// Drag distance before a touch / pen press turns into a scroll (the device touch slop; a
  /// mouse uses `NvGesturePolicy.mouseDragSlopPx`). Reported to the core pointer stage too.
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
  Set<int>? _suppressedOverlayNodes;

  /// Takes keyboard focus on every pointer down so `Escape` reaches the canvas.
  FocusNode? focusNode;

  /// Reused background fill (no per-paint `Paint`).
  final Paint _backgroundPaint = Paint();
  NvScenePainter _painter;
  bool _ownsPainter;
  final NvCanvasSemanticsAssembler _semantics = NvCanvasSemanticsAssembler();
  final Map<int, _Gesture> _gestures = <int, _Gesture>{};

  /// Scratch for the overlays one press light-dismisses, and its sink (both reused per press).
  final List<int> _dismissed = <int>[];
  late final void Function(int) _dismiss = _dismissed.add;

  NvCanvasController get controller => _controller;
  set controller(NvCanvasController value) {
    if (identical(value, _controller)) {
      return;
    }
    if (attached) {
      _controller.removeListener(_onFrame);
      value.addListener(_onFrame);
    }
    _controller = value;
    _gestures.clear();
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

  @override
  bool get alwaysNeedsCompositing => _painter.hasLayerPainters;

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
      if (attached) _bindRepaints(true);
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

  void _bindRepaints(bool listen) => _bindRepaintsFor(_painter.tablePainters, _painter.layerPainters, listen);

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

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _controller.addListener(_onFrame);
    _reportGestureSettings();
    _bindRepaints(true);
  }

  @override
  void detach() {
    _bindRepaints(false);
    _controller.removeListener(_onFrame);
    _gestures.clear();
    super.detach();
  }

  @override
  void dispose() {
    _semantics.clear();
    if (_ownsPainter) {
      _painter.dispose();
    }
    super.dispose();
  }

  void _onFrame() {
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

  @override
  void handleEvent(PointerEvent event, BoxHitTestEntry entry) {
    final c = _controller;
    if (c.isDisposed) {
      return;
    }
    final p = event.localPosition;
    final ts = event.timeStamp.inMicroseconds;
    switch (event) {
      case PointerScrollEvent(:final scrollDelta):
        // Through the signal resolver: only the innermost scrollable (this canvas or an
        // enclosing Flutter scroll view) consumes one wheel event.
        final scroller = c.scrollableAt(p);
        if (scroller != null) {
          GestureBinding.instance.pointerSignalResolver
              .register(event, (_) => c.isDisposed ? null : c.scrollBy(scroller, scrollDelta));
        } else if (c.isBlockedByModalBackdrop(p)) {
          GestureBinding.instance.pointerSignalResolver.register(event, (_) {});
        }
      case PointerPanZoomStartEvent(:final pointer):
        // Trackpad two-finger scroll (desktop): pan deltas scroll the container under the start.
        _gestures[pointer] = _Gesture(null, c.scrollableAt(p), p, PointerDeviceKind.trackpad)..dragging = true;
      case PointerPanZoomUpdateEvent(:final pointer, :final localPanDelta):
        if (_gestures[pointer]?.scroller case final scroller?) {
          c.scrollBy(scroller, -localPanDelta);
        }
      case PointerPanZoomEndEvent(:final pointer):
        _gestures.remove(pointer);
      case PointerDownEvent(:final pointer, :final buttons, :final kind):
        // The core `PointerTable` bound in effect: a contact beyond it is ignored, as the core
        // refuses it.
        if (_gestures.length >= c.maxPointers) {
          return;
        }
        focusNode?.requestFocus();
        // Light dismiss and focus move only on a primary press (W3C `isPrimary` with button 0, the
        // Skia / Web rule): the first pointer of a gesture with the primary button alone. One
        // deepest-painted hit feeds the top-layer policy and press focus. Like every host (the
        // `nativeview_layout::top_layer_press` contract): the closes go first, then the press continues
        // (focus, `pointerDown`) unless a modal stopped it, so a dismissing press is not swallowed.
        // An unknown hit (the runtime could not answer) skips the policy and press focus rather
        // than reading as "outside every overlay".
        // W3C `isPrimary` per device kind (the core `PointerTable` rule): a pen or a finger down
        // while the mouse is held is still primary for its kind.
        final isPrimary = kind == PointerDeviceKind.mouse || _gestures.values.every((g) => g.kind != kind);
        final primary = buttons == kPrimaryButton && isPrimary;
        if (c.pressHit(p) case final pressHit?) {
          _dismissed.clear();
          final press = c.topLayerPress(p, pressHit, _dismiss);
          if (primary && press.outcome == OverlayPress.lightDismiss) {
            c.dispatchClose(_dismissed);
          }
          if (press.modalBarrier) {
            return;
          }
          if (primary) {
            c.focusOnPress(pressHit);
          }
        }
        final g = _gestures[pointer] =
            _Gesture(c.hitTest(p), c.scrollableAt(p), p, kind, primary: primary, isPrimary: isPrimary);
        if (g.target case final target?) {
          c.dispatch([_pointer(NvInteractionEvent.pointerDown, target, event, g, button: _button(buttons))]);
        }
      case PointerMoveEvent(:final pointer, :final delta):
        final g = _gestures[pointer];
        if (g == null) {
          return;
        }
        final slop = g.mouse ? NvGesturePolicy.mouseDragSlopPx.toDouble() : _touchSlop;
        if (!g.dragging && g.scroller != null && (p - g.start).distance >= slop) {
          g.dragging = true;
          // The scroll takes the pointer over: the press target sees a cancel, not an up.
          if (g.target case final target?) {
            c.dispatch([_pointer(NvInteractionEvent.pointerCancel, target, event, g)]);
          }
        }
        if (g.dragging) {
          c.scrollBy(g.scroller!, -delta);
        } else if (g.target case final target?) {
          c.dispatch([_pointer(NvInteractionEvent.pointerMove, target, event, g)]);
        }
      case PointerUpEvent(:final pointer):
        final g = _gestures.remove(pointer);
        final target = g?.target;
        if (g == null || target == null || g.dragging) {
          return;
        }
        c.dispatch([
          _pointer(NvInteractionEvent.pointerUp, target, event, g),
          if (g.primary && c.hitTest(p) == target) RuntimeEvent.press(target, p.dx, p.dy, timestampUs: ts),
        ]);
      case PointerCancelEvent(:final pointer):
        final g = _gestures.remove(pointer);
        if (g != null && !g.dragging && g.target != null) {
          c.dispatch([_pointer(NvInteractionEvent.pointerCancel, g.target!, event, g)]);
        }
      default:
    }
  }

  /// One targeted pointer event with the OS pointer id, kind, W3C `isPrimary` and, for touch /
  /// stylus, the normalized pressure and contact size.
  static RuntimeEvent _pointer(NvInteractionEvent kind, int target, PointerEvent e, _Gesture g, {int button = 0}) {
    final p = e.localPosition;
    return RuntimeEvent.pointer(kind, target, p.dx, p.dy,
        pointerId: e.pointer,
        button: button,
        pointerButtons: e.buttons,
        pointerType: _pointerType(e.kind),
        isPrimary: g.isPrimary,
        pointerExt: g.mouse ? null : _ext(e),
        timestampUs: e.timeStamp.inMicroseconds);
  }

  static int _pointerType(PointerDeviceKind kind) => switch (kind) {
        PointerDeviceKind.touch => nvPointerTypeTouch,
        PointerDeviceKind.stylus || PointerDeviceKind.invertedStylus => nvPointerTypePen,
        _ => nvPointerTypeMouse,
      };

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
    final useLayers = _painter.hasLayerPainters;
    context.pushClipRect(useLayers && needsCompositing, offset, Offset.zero & size, (ctx, off) {
      if (_background case final bg?) {
        ctx.canvas.drawRect(off & size, _backgroundPaint..color = bg);
      }
      if (_controller.isDisposed) {
        return;
      }
      _controller.withTree((tree) => useLayers
          ? _painter.paintWithContext(ctx, tree, off,
              resources: _controller.resources,
              defaultFontFamily: _controller.defaultFontFamily,
              suppressedNodes: _suppressedOverlayNodes)
          : _painter.paint(ctx.canvas, tree, off,
              resources: _controller.resources,
              defaultFontFamily: _controller.defaultFontFamily,
              suppressedNodes: _suppressedOverlayNodes));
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
