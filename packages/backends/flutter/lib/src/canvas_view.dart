/// Zero-PlatformView Flutter host widget: one [RenderBox] that lays the runtime surface out at its
/// size, paints the published scene with [NvScenePainter], turns pointers into runtime input
/// (press, pointer down/move/up, drag and wheel scrolling, top-layer light dismiss), forwards the
/// close-request keys (`Escape`, system Back as `GoBack`), and exposes live semantics.
library;

import 'dart:ui' show DisplayFeatureType;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, listEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'canvas_keys.dart';
import 'canvas_semantics.dart';
import 'canvas_trackpad.dart';
import 'canvas_controller.dart';
import 'display_corners.dart';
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
  const NvCanvasView({super.key, required this.controller, this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.overlays, this.autofocus = false, this.displayCornerRadii})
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
  /// Optional override for the host window's physical display corner radii (masked to the edges
  /// this surface actually touches). When omitted, queries [nvDisplayCornersChannel] if registered
  /// and falls back to [inferDisplayCornerRadii].
  final NvDisplayCornerRadiiData? displayCornerRadii;

  @override
  State<NvCanvasView> createState() => _NvCanvasViewState();
}

/// Close requests ([INV:close-request-single-path]): `Escape` and system Back are forwarded as
/// plain key DOWN + UP to the focused node and the runtime closes the overlay that owns them; the
/// host only answers the platform's synchronous "consumed?" question from
/// [NvCanvasController.interceptsBack] (Back pops the route iff neither an open overlay nor the app
/// wants it).
class _NvCanvasViewState extends State<NvCanvasView> with WidgetsBindingObserver {
  final FocusNode _focus = FocusNode(debugLabel: 'NvCanvasView');
  final GlobalKey _surfaceKey = GlobalKey();
  final NvTreeWalk _overlayWalk = NvTreeWalk();
  NvOverlayCapture _captured = NvOverlayCapture.empty;
  bool _listening = false;
  bool _inBackground = false;
  bool _tabHandled = false;
  Rect? _reportedSurface;
  NvDisplayCornerRadiiData? _platformDisplayCorners;
  bool _platformCornersUnsupported = false;
  bool _platformCornersQueryInFlight = false;
  bool _platformCornersNeedsRequery = false;

  bool get _hasOverlays => widget.overlays != null && widget.overlays!.isNotEmpty;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _syncLeaves(null);
    _syncOverlayListener(null);
    widget.controller.focusedNode.addListener(_onFocusedNodeChanged);
    _captureOverlays();
    _queryPlatformDisplayCorners();
    _trackPosition();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncMediaQueryMetrics();
  }

  @override
  void didChangeMetrics() {
    super.didChangeMetrics();
    if (mounted) {
      _queryPlatformDisplayCorners();
      _syncMediaQueryMetrics();
    }
  }

  void _queryPlatformDisplayCorners() {
    if (widget.displayCornerRadii != null || _platformCornersUnsupported) return;
    if (_platformCornersQueryInFlight) {
      _platformCornersNeedsRequery = true;
      return;
    }
    _platformCornersQueryInFlight = true;
    queryPlatformDisplayCorners().then((result) {
      if (!mounted) return;
      if (result.unsupported) {
        _platformCornersUnsupported = true;
        _platformCornersNeedsRequery = false;
        return;
      }
      if (result.corners != _platformDisplayCorners) {
        _platformDisplayCorners = result.corners;
        _syncMediaQueryMetrics();
      }
    }).whenComplete(() {
      _platformCornersQueryInFlight = false;
      if (_platformCornersNeedsRequery && mounted) {
        _platformCornersNeedsRequery = false;
        _queryPlatformDisplayCorners();
      }
    });
  }

  Size? _physicalDisplayLogicalSize() {
    final view = View.maybeOf(context);
    if (view == null) return null;
    final display = view.display;
    final displayDpr = display.devicePixelRatio;
    if (display.size.isFinite && !display.size.isEmpty && displayDpr.isFinite && displayDpr > 0) {
      return Size(display.size.width / displayDpr, display.size.height / displayDpr);
    }
    final viewDpr = view.devicePixelRatio;
    if (view.physicalSize.isFinite && !view.physicalSize.isEmpty && viewDpr.isFinite && viewDpr > 0) {
      return Size(view.physicalSize.width / viewDpr, view.physicalSize.height / viewDpr);
    }
    return null;
  }

  /// Follows this view through the window: an ancestor can move it without rebuilding, laying out or
  /// repainting it. A post-frame callback runs with frames that happen anyway and asks for none.
  void _trackPosition() => WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        if (_surfaceInWindow() case final rect? when rect != _reportedSurface) _syncMediaQueryMetrics();
        _trackPosition();
      });

  /// Where the canvas is in the window; null before its first layout.
  Rect? _surfaceInWindow() {
    final ro = _surfaceKey.currentContext?.findRenderObject();
    if (ro is! RenderBox || !ro.attached || !ro.hasSize || ro.size.isEmpty) return null;
    return ro.localToGlobal(Offset.zero) & ro.size;
  }

  void _syncMediaQueryMetrics() {
    final mq = MediaQuery.maybeOf(context);
    if (mq == null || widget.controller.isDisposed) return;
    final vp = mq.viewPadding;
    final surface = _reportedSurface = _surfaceInWindow();
    final cutouts = <NvWindowRect>[
      for (final f in mq.displayFeatures)
        if (f.type == DisplayFeatureType.cutout && !f.bounds.isEmpty)
          (x: f.bounds.left, y: f.bounds.top, width: f.bounds.width, height: f.bounds.height),
    ];
    final rawCorners = widget.displayCornerRadii ??
        _platformDisplayCorners ??
        inferDisplayCornerRadii(
          platform: defaultTargetPlatform,
          logicalSize: mq.size,
          devicePixelRatio: mq.devicePixelRatio,
          viewPadding: vp,
          physicalScreenSize: _physicalDisplayLogicalSize(),
        );
    final maskedCorners = surface == null
        ? null
        : rawCorners.forSurfaceInWindow(
            windowWidth: mq.size.width,
            windowHeight: mq.size.height,
            surface: (x: surface.left, y: surface.top, width: surface.width, height: surface.height),
          );
    widget.controller.reportWindowMetrics(
      safeTop: vp.top, safeRight: vp.right, safeBottom: vp.bottom, safeLeft: vp.left,
      // Which part of a cutout or display corner touches this view is unknown until it has a place.
      displayCutoutReport: surface == null ? null : encodeDisplayCutoutReport(
        safeArea: (top: vp.top, right: vp.right, bottom: vp.bottom, left: vp.left),
        windowWidth: mq.size.width,
        windowHeight: mq.size.height,
        surface: (x: surface.left, y: surface.top, width: surface.width, height: surface.height),
        // iOS leaves `displayFeatures` empty; an iPad's insets are too small to mean a cutout.
        source: defaultTargetPlatform == TargetPlatform.iOS
            ? NvDisplayCutoutSource.iphone
            : NvDisplayCutoutSource.rects,
        rects: cutouts,
      ),
      displayCornerRadii: maskedCorners,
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
    final controllerChanged = !identical(oldWidget.controller, widget.controller);
    if (controllerChanged) {
      _reportedSurface = null; // the new session has no report yet
      oldWidget.controller.focusedNode.removeListener(_onFocusedNodeChanged);
      widget.controller.focusedNode.addListener(_onFocusedNodeChanged);
    }
    _syncLeaves(oldWidget);
    _syncOverlayListener(oldWidget.controller);
    _captureOverlays();
    if (controllerChanged || oldWidget.displayCornerRadii != widget.displayCornerRadii) {
      if (widget.displayCornerRadii == null) {
        _queryPlatformDisplayCorners();
      } else {
        _platformCornersNeedsRequery = false;
      }
      _syncMediaQueryMetrics();
    }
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
      final mods = kb.isShiftPressed ? nvEventFlagModShift : 0;
      final disp = c.forwardKeyDisposition('Tab', 'Tab', down: true, modifiers: mods);
      if (c.isKeyDefaultPrevented(disp)) {
        _tabHandled = true;
        return KeyEventResult.handled;
      }
      final handled = c.traverseFocus(reverse: kb.isShiftPressed, flags: nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView);
      _tabHandled = handled;
      return handled ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    if (event.logicalKey == LogicalKeyboardKey.escape) {
      final consumed = c.forwardCloseKey(closeKeyEscape, code: 'Escape', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
      if (consumed) return KeyEventResult.handled;
      if (event is! KeyUpEvent && c.handleSelectionKey(closeKeyEscape, 0)) return KeyEventResult.handled;
      return KeyEventResult.ignored;
    }
    if (event.logicalKey == LogicalKeyboardKey.goBack) {
      final consumed = c.forwardCloseKey(closeKeyGoBack, code: 'BrowserBack', down: event is! KeyUpEvent, repeat: event is KeyRepeatEvent);
      return consumed ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    final kb = HardwareKeyboard.instance;
    final primaryPasteMod = defaultTargetPlatform == TargetPlatform.macOS
        ? (kb.isMetaPressed && !kb.isControlPressed)
        : (kb.isControlPressed && !kb.isMetaPressed);
    final isPasteShortcut = event is KeyDownEvent &&
        (event.logicalKey == LogicalKeyboardKey.paste ||
            (event.logicalKey == LogicalKeyboardKey.keyV && primaryPasteMod && !kb.isAltPressed));
    if (!_focus.hasPrimaryFocus) {
      if (isPasteShortcut && _focus.hasFocus) {
        final editable = _findFocusedEditable(FocusManager.instance.primaryFocus);
        if (editable != null && editable.textEditingValue.composing.isValid && !editable.textEditingValue.composing.isCollapsed) {
          return KeyEventResult.ignored;
        }
        final mapped = nvKeyFromFlutterEvent(event);
        if (mapped != null) {
          final keyDisp = c.forwardKeyDisposition(mapped.key, mapped.code, down: true, modifiers: mapped.modifiers);
          if (c.isKeyDefaultPrevented(keyDisp)) return KeyEventResult.handled;
        }
        return _dispatchPasteShortcut(c, mapped?.modifiers ?? 0);
      }
      return KeyEventResult.ignored;
    }
    final mapped = nvKeyFromFlutterEvent(event);
    if (mapped == null) return KeyEventResult.ignored;
    final disp = c.forwardKeyDisposition(mapped.key, mapped.code, down: event is! KeyUpEvent, modifiers: mapped.modifiers);
    if (c.isKeyDefaultPrevented(disp)) return KeyEventResult.handled;
    if (isPasteShortcut) {
      return _dispatchPasteShortcut(c, mapped.modifiers);
    }
    if (disp != nvInputDispositionPassThrough) return KeyEventResult.handled;
    if (event is! KeyUpEvent && c.handleSelectionKey(mapped.key, mapped.modifiers)) {
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  static EditableTextState? _findFocusedEditable(FocusNode? primaryFocus) {
    final ctx = primaryFocus?.context;
    if (ctx == null) return null;
    if (ctx is StatefulElement && ctx.state is EditableTextState) {
      return ctx.state as EditableTextState;
    }
    return ctx.findAncestorStateOfType<EditableTextState>();
  }

  static void _applyPermittedPaste(EditableTextState editable, String pasted) {
    if (pasted.isEmpty || !editable.mounted || editable.widget.readOnly) return;
    final current = editable.textEditingValue;
    final sel = current.selection.isValid
        ? current.selection
        : TextSelection.collapsed(offset: current.text.length);
    final start = sel.start.clamp(0, current.text.length);
    final end = sel.end.clamp(start, current.text.length);
    final nextText = current.text.replaceRange(start, end, pasted);
    final nextValue = current.copyWith(
      text: nextText,
      selection: TextSelection.collapsed(offset: start + pasted.length),
      composing: TextRange.empty,
    );
    editable.userUpdateTextEditingValue(nextValue, SelectionChangedCause.keyboard);
  }

  KeyEventResult _dispatchPasteShortcut(NvCanvasController c, int mods) {
    // Capture focused target and editable control synchronously at key-event time so focus
    // changes during the async clipboard read never misroute or mutate another control.
    final capturedFocused = c.focusedNodeId;
    final capturedModal = c.withTree((t) => t.s.facts.topmostModal);
    final capturedTarget = capturedFocused != 0 ? capturedFocused : (capturedModal != 0 ? capturedModal : rootNodeId);
    final capturedFocusNode = FocusManager.instance.primaryFocus;
    final capturedEditable = _findFocusedEditable(capturedFocusNode);
    Clipboard.getData(Clipboard.kTextPlain).then((data) {
      if (!mounted || c.isDisposed) return;
      if (c.focusedNodeId != capturedFocused || c.withTree((t) => t.s.facts.topmostModal) != capturedModal) return;
      if (capturedFocusNode != null && !identical(FocusManager.instance.primaryFocus, capturedFocusNode)) {
        return;
      }
      final disp = c.forwardPasteDisposition(text: data?.text, modifiers: mods, nodeId: capturedTarget);
      if (c.isKeyDefaultPrevented(disp)) return;
      // Re-verify target identity AFTER `forwardPasteDisposition` in case the app's `on_paste`
      // handler moved focus or modal state without calling `prevent_default()`.
      if (!mounted || c.isDisposed) return;
      if (c.focusedNodeId != capturedFocused || c.withTree((t) => t.s.facts.topmostModal) != capturedModal) return;
      if (capturedFocusNode != null && !identical(FocusManager.instance.primaryFocus, capturedFocusNode)) {
        return;
      }
      final pasted = data?.text;
      if (capturedEditable != null && pasted != null && pasted.isNotEmpty) {
        _applyPermittedPaste(capturedEditable, pasted);
      }
    });
    return KeyEventResult.handled;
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
    return ValueListenableBuilder<bool>(
      valueListenable: c.interceptsBack,
      builder: (context, intercepts, child) => PopScope<Object?>(
        canPop: !intercepts,
        onPopInvokedWithResult: (didPop, _) {
          // The answer of a paired app comes too late to pop anything here.
          if (didPop || c.forwardCloseKeyPress(closeKeyGoBack, code: 'BrowserBack') || c.isPairConnected) return;
          // Nobody wanted it after all: what the system would have done.
          final navigator = Navigator.maybeOf(context);
          navigator != null && navigator.canPop() ? navigator.pop() : SystemNavigator.pop();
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
