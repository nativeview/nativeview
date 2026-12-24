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
import 'pointer_scrub.dart' show nvPointerTypeOf;
import 'scene_effects.dart';
import 'scene_painter.dart';
import 'scene_tree.dart';
import 'scroll_paging.dart';
import 'table_dispatch.dart' show NvTableLeaf;
import 'table_overlay.dart';

part 'canvas_arena.dart';
part 'canvas_overlay_mount.dart';
part 'canvas_render_box.dart';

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
