/// Zero-PlatformView Flutter host widget: one [RenderBox] that lays the runtime surface out at its
/// size, paints the published scene with [NvScenePainter], turns pointers into runtime input
/// (press, pointer down/move/up, drag and wheel scrolling, top-layer light dismiss), forwards the
/// close-request keys (`Escape`, system Back as `GoBack`), and exposes live semantics.
library;

import 'dart:ui' show DisplayFeatureType;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_keys.dart';
import 'canvas_semantics.dart';
import 'canvas_trackpad.dart';
import 'canvas_controller.dart';
import 'scene_effects.dart';
import 'scene_painter.dart';
import 'scene_tree.dart';
import 'scroll_paging.dart';
import 'table_dispatch.dart' show NvTableLeaf;
import 'table_overlay.dart';

part 'canvas_arena.dart';
part 'canvas_overlay_mount.dart';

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
  bool _tabHandled = false;

  bool get _hasOverlays => widget.overlays != null && widget.overlays!.isNotEmpty;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _syncLeaves(null);
    _syncOverlayListener(null);
    widget.controller.focusedNode.addListener(_onFocusedNodeChanged);
    _captureOverlays();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncMediaQueryMetrics();
  }

  @override
  void didChangeMetrics() {
    super.didChangeMetrics();
    if (mounted) _syncMediaQueryMetrics();
  }

  void _syncMediaQueryMetrics() {
    final mq = MediaQuery.maybeOf(context);
    if (mq == null || widget.controller.isDisposed) return;
    final vp = mq.viewPadding;
    final w = mq.size.width, h = mq.size.height;
    final rects = <NvDisplayCutoutRectData>[];
    var primaryKind = NvDisplayCutoutKind.none;
    for (final df in mq.displayFeatures) {
      if (df.type != DisplayFeatureType.cutout) continue;
      final b = df.bounds;
      if (b.isEmpty) continue;
      final (k, e, r) = classifyDisplayCutoutRect(b.left, b.top, b.width, b.height, w, h);
      rects.add(NvDisplayCutoutRectData(x: b.left, y: b.top, width: b.width, height: b.height, cornerRadius: r, kind: k, edge: e));
      if (primaryKind == NvDisplayCutoutKind.none) primaryKind = k;
    }
    // iOS Flutter leaves `displayFeatures` empty; infer Dynamic Island / Notch from `viewPadding`.
    if (rects.isEmpty && vp.top >= 54 && w > 0 && w <= 460) {
      final py = vp.top >= 61 ? 14.0 : 11.0;
      rects.add(NvDisplayCutoutRectData(
        x: (w - 126) * 0.5, y: py, width: 126, height: 37, cornerRadius: 18.5,
        kind: NvDisplayCutoutKind.dynamicIsland, edge: NvDisplayCutoutEdge.top,
      ));
      primaryKind = NvDisplayCutoutKind.dynamicIsland;
    } else if (rects.isEmpty && vp.top >= 40 && w > 0 && w <= 460) {
      rects.add(NvDisplayCutoutRectData(
        x: (w - 162) * 0.5, y: 0, width: 162, height: 34, cornerRadius: 18,
        kind: NvDisplayCutoutKind.notch, edge: NvDisplayCutoutEdge.top,
      ));
      primaryKind = NvDisplayCutoutKind.notch;
    }
    final payload = encodeDisplayCutout(
      safeTop: rects.isEmpty ? 0 : vp.top,
      safeRight: rects.isEmpty ? 0 : vp.right,
      safeBottom: rects.isEmpty ? 0 : vp.bottom,
      safeLeft: rects.isEmpty ? 0 : vp.left,
      kind: primaryKind,
      rects: rects,
    );
    widget.controller.reportWindowMetrics(
      safeTop: vp.top, safeRight: vp.right, safeBottom: vp.bottom, safeLeft: vp.left,
      displayCutoutPayload: payload,
    );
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
    if (!identical(oldWidget.controller, widget.controller)) {
      oldWidget.controller.focusedNode.removeListener(_onFocusedNodeChanged);
      widget.controller.focusedNode.addListener(_onFocusedNodeChanged);
    }
    _syncLeaves(oldWidget);
    _syncOverlayListener(oldWidget.controller);
    _captureOverlays();
  }

  /// Registers this view's module leaves on the controller: overlay leaf measurers, and the host
  /// environment report naming every table a painter, layer painter or overlay realizes.
  void _syncLeaves(NvCanvasView? old) {
    final c = widget.controller, overlays = widget.overlays, painter = widget.painter;
    if (overlays != null || (identical(old?.controller, c) && old?.overlays != null)) c.syncOverlayLeafMeasurers(overlays);
    c.reportHostLeaves(<NvTableLeaf>[
      ...?(painter?.tablePainters ?? widget.tablePainters), ...?(painter?.layerPainters ?? widget.layerPainters), ...?overlays,
    ]);
  }

  bool _isFocusOwningOverlay(int nodeId) =>
      nodeId != 0 && _captured.entries.any((e) => e.snapshot.nodeId == nodeId && e.overlay.ownsKeyboardFocus);

  void _onFocusedNodeChanged() {
    if (!mounted || !_hasOverlays || !_focus.hasFocus || _focus.hasPrimaryFocus) return;
    final target = widget.controller.focusedNodeId;
    if (target != 0 && !_isFocusOwningOverlay(target)) _focus.requestFocus();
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
      (tree) => captureTableOverlays(tree, overlays,
          defaultFontFamily: widget.controller.defaultFontFamily, walk: _overlayWalk, resources: widget.controller.resources),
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
    widget.controller.focusedNode.removeListener(_onFocusedNodeChanged);
    if (_listening) {
      widget.controller.removeListener(_onOverlayFrame);
      _listening = false;
    }
    _focus.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final c = widget.controller;
    if (event.logicalKey == LogicalKeyboardKey.tab) {
      if (event is KeyUpEvent) {
        final was = _tabHandled;
        _tabHandled = false;
        return was ? KeyEventResult.handled : KeyEventResult.ignored;
      }
      final kb = HardwareKeyboard.instance;
      if (kb.isControlPressed || kb.isAltPressed || kb.isMetaPressed) {
        _tabHandled = false;
        return KeyEventResult.ignored;
      }
      final handled = c.traverseFocus(reverse: kb.isShiftPressed, flags: nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView);
      _tabHandled = handled;
      return handled ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    if (event.logicalKey == LogicalKeyboardKey.escape) {
      final consumed = c.forwardCloseKey(closeKeyEscape, code: 'Escape', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
      return consumed ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    if (event.logicalKey == LogicalKeyboardKey.goBack) {
      final consumed = c.forwardCloseKey(closeKeyGoBack, code: 'BrowserBack', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
      return consumed ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    if (!_focus.hasPrimaryFocus) return KeyEventResult.ignored;
    final mapped = nvKeyFromFlutterEvent(event);
    if (mapped == null) return KeyEventResult.ignored;
    return c.forwardKey(mapped.key, mapped.code, down: event is! KeyUpEvent, modifiers: mapped.modifiers)
        ? KeyEventResult.handled
        : KeyEventResult.ignored;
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
      chromeOwnedOverlayNodes: _captured.chromeOwnedNodeIds.isEmpty ? null : _captured.chromeOwnedNodeIds,
      nativePointerOverlayNodes: _captured.nativePointerNodeIds.isEmpty ? null : _captured.nativePointerNodeIds,
      focusNode: _focus,
    );
    if (!_hasOverlays) return surface;
    final epoch = _captured.sceneEpoch;
    // Text overlays share this tap region (`groupId`): presses on the canvas leave focus to press focus.
    return TapRegion(
      groupId: c,
      child: Stack(
        fit: StackFit.expand,
        clipBehavior: Clip.hardEdge,
        children: <Widget>[
          surface,
          for (final entry in _captured.entries) _buildPositionedOverlay(context, c, epoch, entry),
        ],
      ),
    );
  }

  /// Light status / navigation bar icons over a dark app, dark icons over a light one; with no
  /// declared scheme, the OS appearance ([MediaQuery.maybePlatformBrightnessOf]) decides.
  static SystemUiOverlayStyle _systemBarStyle(BuildContext context, int scheme) {
    final dark = switch (scheme) {
      nvColorSchemeDark => true,
      nvColorSchemeLight => false,
      _ => MediaQuery.maybePlatformBrightnessOf(context) == Brightness.dark,
    };
    return dark ? SystemUiOverlayStyle.light : SystemUiOverlayStyle.dark;
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    // The app's `color_scheme` styles the status and navigation bars this canvas lies under.
    return ValueListenableBuilder<int>(
      valueListenable: c.colorScheme,
      builder: (context, scheme, child) =>
          AnnotatedRegion<SystemUiOverlayStyle>(value: _systemBarStyle(context, scheme), child: child!),
      child: _buildPopScope(c),
    );
  }

  Widget _buildPopScope(NvCanvasController c) {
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
    return c.dispatchPointer(RuntimeEvent.pointerRaw(kind, p.dx, p.dy,
        pointerId: mouse ? 1 : e.pointer,
        button: button,
        pointerButtons: e.buttons,
        pointerType: _pointerType(e.kind),
        pointerExt: mouse ? null : _ext(e),
        timestampUs: e.timeStamp.inMicroseconds));
  }

  /// Cancels contact [pointer] in the core: an enclosing Flutter recognizer took it.
  void _cancel(int pointer, PointerDeviceKind kind) {
    if (!_controller.isDisposed) {
      _controller.dispatchPointer(RuntimeEvent.pointerRaw(NvInteractionEvent.pointerCancel, 0, 0,
          pointerId: kind == PointerDeviceKind.mouse ? 1 : pointer, pointerType: _pointerType(kind)));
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
    context.pushClipRect(alwaysNeedsCompositing && needsCompositing, offset, Offset.zero & size, (ctx, off) {
      if (_background case final bg?) {
        ctx.canvas.drawRect(off & size, _backgroundPaint..color = bg);
      }
      if (_controller.isDisposed) {
        return;
      }
      _controller.withTree((tree) => alwaysNeedsCompositing
          ? _painter.paintWithContext(ctx, tree, off, resources: _controller.resources, defaultFontFamily: _controller.defaultFontFamily, suppressedNodes: _suppressedOverlayNodes, chromeOwnedNodes: _chromeOwnedOverlayNodes, devicePixelRatio: _dpr)
          : _painter.paint(ctx.canvas, tree, off, resources: _controller.resources, defaultFontFamily: _controller.defaultFontFamily, suppressedNodes: _suppressedOverlayNodes, chromeOwnedNodes: _chromeOwnedOverlayNodes, devicePixelRatio: _dpr));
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
