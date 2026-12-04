/// Zero-PlatformView Flutter host widget: one [RenderBox] that lays the runtime surface out at its
/// size, paints the published scene with [NveScenePainter], turns pointers into runtime input
/// (press, pointer down/move/up, drag and wheel scrolling, top-layer light dismiss), forwards the
/// close-request keys (`Escape`, system Back as `GoBack`), and exposes live semantics.
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nve_host/nve_host.dart';

import 'canvas_semantics.dart';
import 'nve_canvas_controller.dart';
import 'scene_painter.dart';
import 'scene_tree.dart';
import 'table_overlay.dart';

class NveCanvasView extends StatefulWidget {
  const NveCanvasView({super.key, required this.controller, this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.overlays, this.autofocus = false})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.');

  final NveCanvasController controller;
  final Color? backgroundColor;
  /// Caller-owned painter (caller must call [NveScenePainter.dispose]); mutually exclusive with
  /// [tablePainters] / [layerPainters].
  final NveScenePainter? painter;
  /// Module table / layer painters installed on the view-owned [NveScenePainter] (auto-disposed).
  final List<NveTablePainter>? tablePainters;
  final List<NveTableLayerPainter>? layerPainters;
  /// Pluggable interactive Flutter widget overlays mounted over the canvas for matching tables.
  final List<NveTableOverlay<NveOverlayNodeSnapshot>>? overlays;
  /// Takes keyboard focus on first build (a press on the canvas always takes it).
  final bool autofocus;

  @override
  State<NveCanvasView> createState() => _NveCanvasViewState();
}

/// Close requests ([INV:close-request-single-path]): `Escape` and system Back are forwarded as
/// plain key DOWN + UP to the focused node and the runtime closes the overlay that owns them; the
/// host only answers the platform's synchronous "consumed?" question from
/// [NveCanvasController.closeRequestTarget] (Back pops the route iff no open overlay owns the
/// request).
class _NveCanvasViewState extends State<NveCanvasView> {
  final FocusNode _focus = FocusNode(debugLabel: 'NveCanvasView');
  final NveTreeWalk _overlayWalk = NveTreeWalk();
  NveOverlayCapture _captured = NveOverlayCapture.empty;
  bool _listening = false;

  bool get _hasOverlays => widget.overlays != null && widget.overlays!.isNotEmpty;

  @override
  void initState() {
    super.initState();
    _syncOverlayListener(null);
    _captureOverlays();
  }

  @override
  void didUpdateWidget(covariant NveCanvasView oldWidget) {
    super.didUpdateWidget(oldWidget);
    _syncOverlayListener(oldWidget.controller);
    _captureOverlays();
  }

  void _syncOverlayListener(NveCanvasController? previous) {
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
      _captured = NveOverlayCapture.empty;
      return;
    }
    _captured = widget.controller.withTree(
      (tree) => captureTableOverlays(tree, overlays, defaultFontFamily: widget.controller.defaultFontFamily, walk: _overlayWalk),
    );
  }

  void _onOverlayFrame() {
    if (!mounted) return;
    _captureOverlays();
    setState(() {});
  }

  @override
  void dispose() {
    if (_listening) {
      widget.controller.removeListener(_onOverlayFrame);
      _listening = false;
    }
    _focus.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event.logicalKey != LogicalKeyboardKey.escape) {
      return KeyEventResult.ignored;
    }
    final c = widget.controller;
    final consumed = c.forwardCloseKey(closeKeyEscape,
        code: 'Escape', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
    return consumed ? KeyEventResult.handled : KeyEventResult.ignored;
  }

  Widget _buildSurfaceWithOverlays(BuildContext context, NveCanvasController c) {
    final surface = _NveCanvasSurface(
      controller: c,
      backgroundColor: widget.backgroundColor,
      painter: widget.painter,
      tablePainters: widget.tablePainters,
      layerPainters: widget.layerPainters,
      suppressedOverlayNodes: _captured.suppressedNodeIds.isEmpty ? null : _captured.suppressedNodeIds,
      focusNode: _focus,
    );
    if (_captured.entries.isEmpty) {
      return surface;
    }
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

  Widget _buildPositionedOverlay(
    BuildContext context,
    NveCanvasController c,
    int epoch,
    NveCapturedOverlay entry,
  ) {
    final snap = entry.snapshot;
    final child = KeyedSubtree(
      key: ValueKey<(Key64, int, int)>((entry.overlay.tableKey, epoch, snap.nodeId)),
      child: entry.overlay.buildErased(context, c, snap),
    );
    final positioned = Positioned.fromRect(rect: snap.rect, child: child);
    final clip = snap.clipRect;
    if (clip == null) {
      return positioned;
    }
    return Positioned.fromRect(
      rect: clip,
      child: ClipRect(
        child: Stack(
          fit: StackFit.expand,
          clipBehavior: Clip.hardEdge,
          children: <Widget>[
            Positioned.fromRect(rect: snap.rect.shift(-clip.topLeft), child: child),
          ],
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

class _NveCanvasSurface extends LeafRenderObjectWidget {
  const _NveCanvasSurface({required this.controller, this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.suppressedOverlayNodes, required this.focusNode});

  final NveCanvasController controller;
  final Color? backgroundColor;
  final NveScenePainter? painter;
  final List<NveTablePainter>? tablePainters;
  final List<NveTableLayerPainter>? layerPainters;
  final Set<int>? suppressedOverlayNodes;
  final FocusNode focusNode;

  @override
  RenderNveCanvas createRenderObject(BuildContext context) => RenderNveCanvas(
        controller: controller, devicePixelRatio: MediaQuery.maybeDevicePixelRatioOf(context) ?? 1,
        backgroundColor: backgroundColor, painter: painter, tablePainters: tablePainters,
        layerPainters: layerPainters, suppressedOverlayNodes: suppressedOverlayNodes, focusNode: focusNode,
      );

  @override
  void updateRenderObject(BuildContext context, RenderNveCanvas renderObject) {
    renderObject
      ..controller = controller
      ..devicePixelRatio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1
      ..backgroundColor = backgroundColor
      ..suppressedOverlayNodes = suppressedOverlayNodes
      ..configurePainter(painter: painter, tablePainters: tablePainters, layerPainters: layerPainters)
      ..focusNode = focusNode;
  }
}

final class _Gesture {
  _Gesture(this.target, this.scroller, this.start, {this.primary = false});

  final int? target;
  final int? scroller;
  final Offset start;

  /// Started as a primary press: only it ends in a `Press` (a click is button 0 only).
  final bool primary;
  bool dragging = false;
}

class RenderNveCanvas extends RenderBox {
  RenderNveCanvas({required NveCanvasController controller, double devicePixelRatio = 1, Color? backgroundColor, NveScenePainter? painter, List<NveTablePainter>? tablePainters, List<NveTableLayerPainter>? layerPainters, Set<int>? suppressedOverlayNodes, this.focusNode})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.'),
        _controller = controller, _dpr = devicePixelRatio, _background = backgroundColor,
        _suppressedOverlayNodes = suppressedOverlayNodes,
        _painter = painter ?? NveScenePainter(tablePainters: tablePainters, layerPainters: layerPainters),
        _ownsPainter = painter == null;

  /// Drag distance before a press turns into a scroll (Flutter's touch slop).
  static const double dragSlop = kTouchSlop;

  NveCanvasController _controller;
  double _dpr;
  Color? _background;
  Set<int>? _suppressedOverlayNodes;

  /// Takes keyboard focus on every pointer down so `Escape` reaches the canvas.
  FocusNode? focusNode;

  /// Reused background fill (no per-paint `Paint`).
  final Paint _backgroundPaint = Paint();
  NveScenePainter _painter;
  bool _ownsPainter;
  final NveCanvasSemanticsAssembler _semantics = NveCanvasSemanticsAssembler();
  final Map<int, _Gesture> _gestures = <int, _Gesture>{};

  /// Scratch for the overlays one press light-dismisses, and its sink (both reused per press).
  final List<int> _dismissed = <int>[];
  late final void Function(int) _dismiss = _dismissed.add;

  NveCanvasController get controller => _controller;
  set controller(NveCanvasController value) {
    if (identical(value, _controller)) {
      return;
    }
    if (attached) {
      _controller.removeListener(_onFrame);
      value.addListener(_onFrame);
    }
    _controller = value;
    _gestures.clear();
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

  NveScenePainter get painter => _painter;

  /// Swaps in a caller-owned [value], or (with `null`) a painter this render object owns; a
  /// previously owned painter is disposed.
  set painter(NveScenePainter? value) => configurePainter(painter: value);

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
  void configurePainter({NveScenePainter? painter, List<NveTablePainter>? tablePainters, List<NveTableLayerPainter>? layerPainters}) {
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
      final next = painter ?? NveScenePainter(tablePainters: tablePainters, layerPainters: layerPainters);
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

  void _bindRepaintsFor(List<NveTablePainter> tables, List<NveTableLayerPainter> layers, bool listen) {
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
    if (_sameSet(_suppressedOverlayNodes, value)) return;
    _suppressedOverlayNodes = value;
    markNeedsPaint();
    markNeedsSemanticsUpdate();
  }

  static bool _sameSet(Set<int>? a, Set<int>? b) {
    if (identical(a, b)) return true;
    final lenA = a?.length ?? 0, lenB = b?.length ?? 0;
    if (lenA != lenB) return false;
    if (lenA == 0) return true;
    for (final v in a!) {
      if (!b!.contains(v)) return false;
    }
    return true;
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _controller.addListener(_onFrame);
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
        _gestures[pointer] = _Gesture(null, c.scrollableAt(p), p)..dragging = true;
      case PointerPanZoomUpdateEvent(:final pointer, :final localPanDelta):
        if (_gestures[pointer]?.scroller case final scroller?) {
          c.scrollBy(scroller, -localPanDelta);
        }
      case PointerPanZoomEndEvent(:final pointer):
        _gestures.remove(pointer);
      case PointerDownEvent(:final pointer, :final buttons):
        focusNode?.requestFocus();
        // Light dismiss and focus move only on a primary press (W3C `isPrimary` with button 0, the
        // Skia / Web rule): the first pointer of a gesture with the primary button alone. One
        // deepest-painted hit feeds the top-layer policy and press focus. Like every host (the
        // `nve_layout::top_layer_press` contract): the closes go first, then the press continues
        // (focus, `pointerDown`) unless a modal stopped it, so a dismissing press is not swallowed.
        // An unknown hit (the runtime could not answer) skips the policy and press focus rather
        // than reading as "outside every overlay".
        final primary = buttons == kPrimaryButton && _gestures.isEmpty;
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
        final g = _gestures[pointer] = _Gesture(c.hitTest(p), c.scrollableAt(p), p, primary: primary);
        if (g.target case final target?) {
          c.dispatch([
            RuntimeEvent.pointer(NveInteractionEvent.pointerDown, target, p.dx, p.dy,
                button: _button(buttons), timestampUs: ts)
          ]);
        }
      case PointerMoveEvent(:final pointer, :final delta):
        final g = _gestures[pointer];
        if (g == null) {
          return;
        }
        if (!g.dragging && g.scroller != null && (p - g.start).distance >= dragSlop) {
          g.dragging = true;
        }
        if (g.dragging) {
          c.scrollBy(g.scroller!, -delta);
        } else if (g.target case final target?) {
          c.dispatch([RuntimeEvent.pointer(NveInteractionEvent.pointerMove, target, p.dx, p.dy, timestampUs: ts)]);
        }
      case PointerUpEvent(:final pointer):
        final g = _gestures.remove(pointer);
        final target = g?.target;
        if (g == null || target == null) {
          return;
        }
        c.dispatch([
          RuntimeEvent.pointer(NveInteractionEvent.pointerUp, target, p.dx, p.dy, timestampUs: ts),
          if (g.primary && !g.dragging && c.hitTest(p) == target) RuntimeEvent.press(target, p.dx, p.dy, timestampUs: ts),
        ]);
      case PointerCancelEvent(:final pointer):
        final g = _gestures.remove(pointer);
        if (g?.target case final target?) {
          c.dispatch([RuntimeEvent.pointer(NveInteractionEvent.pointerUp, target, p.dx, p.dy, timestampUs: ts)]);
        }
      default:
    }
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
