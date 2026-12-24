/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.context_menu`: attaches
/// secondary-click (`onSecondaryTapDown`) and touch long-press (`onLongPressStart`) triggers
/// over any live scene node, presenting a Material [showMenu] popup (in its own [Navigator]: the
/// app's would cancel the pointer that is still held and may scrub over the menu) with nested submenus,
/// Back navigation, tri-state checkmarks, destructive styling, subtitles, floating
/// `MenuAccessory` [OverlayEntry]s, programmatic `dismiss_revision` handling, and
/// `ContextMenuTable` event dispatch.
library;

import 'dart:math' as math;

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'accessory_surface.dart';
import 'items.dart';
import 'scrub_targets.dart';

final class _BackSentinel {
  const _BackSentinel();
}

const _BackSentinel _backAction = _BackSentinel();

/// Immutable snapshot of one live `nv.context_menu` node captured by [NvContextMenuFlutterOverlay].
final class NvContextMenuOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvContextMenuOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.spec,
    required this.deferred,
    required this.label,
    required this.pointerEventsNone,
    this.dismissRevision = 0,
    this.isRtl = false,
  });

  final NvContextMenuSpec spec;
  final NvContextMenuDeferred deferred;
  final String label;
  final bool pointerEventsNone;
  final int dismissRevision;
  final bool isRtl;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.spec == spec &&
      other.deferred == deferred &&
      other.label == label &&
      other.pointerEventsNone == pointerEventsNone &&
      other.dismissRevision == dismissRevision &&
      other.isRtl == isRtl;

  @override
  int get hashCode => Object.hash(
        nodeId,
        rect,
        visible,
        disabled,
        zOrder,
        clipRect,
        transform,
        spec,
        deferred,
        label,
        pointerEventsNone,
        dismissRevision,
        isRtl,
      );
}

/// Interactive Flutter overlay attaching context menus to any `nv.context_menu` node.
final class NvContextMenuFlutterOverlay extends NvTableOverlay<NvContextMenuOverlaySnapshot> {
  const NvContextMenuFlutterOverlay();

  @override
  Key64 get tableKey => ContextMenuTable.key;

  @override
  bool get suppressesTablePainter => false;

  @override
  NvContextMenuOverlaySnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) {
    final rowDisabled = table.boolean(row, ContextMenuTable.disabled);
    final label = tree.s.str(table, row, ContextMenuTable.label);
    final specId = table.u32(row, ContextMenuTable.spec);
    final defId = table.u32(row, ContextMenuTable.deferredResolution);
    final dismissRevision = table.u32(row, ContextMenuTable.dismissRevision);
    final pointerEventsNone = tree.isPointerEventsNone(index);
    final isRtl = tree.effectiveIsRtl(index);

    var spec = NvContextMenuSpec.empty;
    if (specId != 0 && resources != null) {
      final raw = resources.payload(specId, expectedKind: ContextMenuTable.specResourceKind);
      if (raw != null) {
        spec = NvContextMenuCodec.decodeSpec(raw) ?? NvContextMenuSpec.empty;
      }
    }
    var deferred = NvContextMenuDeferred.empty;
    if (defId != 0 && resources != null) {
      final raw = resources.payload(defId, expectedKind: ContextMenuTable.deferredResolutionResourceKind);
      if (raw != null) {
        deferred = NvContextMenuCodec.decodeDeferred(raw) ?? NvContextMenuDeferred.empty;
      }
    }

    return NvContextMenuOverlaySnapshot(
      nodeId: tree.s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled || rowDisabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      spec: spec,
      deferred: deferred,
      label: label,
      pointerEventsNone: pointerEventsNone,
      dismissRevision: dismissRevision,
      isRtl: isRtl,
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvContextMenuOverlaySnapshot snapshot,
  ) {
    return _NvContextMenuTrigger(
      controller: controller,
      snapshot: snapshot,
    );
  }
}

final class _NvContextMenuTrigger extends StatefulWidget {
  const _NvContextMenuTrigger({
    required this.controller,
    required this.snapshot,
  });

  final NvCanvasController controller;
  final NvContextMenuOverlaySnapshot snapshot;

  @override
  State<_NvContextMenuTrigger> createState() => _NvContextMenuTriggerState();
}

final class _NvContextMenuTriggerState extends State<_NvContextMenuTrigger> {
  final List<OverlayEntry> _accessoryEntries = <OverlayEntry>[];
  final NvScenePainter _accessoryPainter = NvScenePainter();
  final GlobalKey<NavigatorState> _menuNavigator = GlobalKey<NavigatorState>();
  OverlayEntry? _menuEntry;
  LocalHistoryEntry? _backEntry;
  ModalRoute<dynamic>? _backRoute;
  Route<dynamic>? _activeMenuRoute;
  late final NvPointerScrub _scrub = NvPointerScrub(
    controller: () => widget.controller,
    hitTest: (Offset global) => mounted ? nvScrubHitTest(View.of(context).viewId, global) : null,
  );

  /// The latest sample of the pointer held on the trigger.
  PointerEvent? _held;
  int _menuSession = 0;
  int? _pendingDismissSession;
  bool _menuOpen = false;
  bool _dismissRequested = false;

  bool get _enabled {
    final s = widget.snapshot;
    return s.visible && !s.disabled && !s.pointerEventsNone && s.spec.items.isNotEmpty;
  }

  @override
  void didUpdateWidget(covariant _NvContextMenuTrigger oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_menuOpen &&
        (widget.snapshot.dismissRevision != oldWidget.snapshot.dismissRevision || !_enabled)) {
      _scheduleProgrammaticDismiss();
    }
  }

  @override
  void dispose() {
    _pendingDismissSession = null;
    _menuSession++;
    _dismissRequested = true;
    final entries = List<OverlayEntry>.of(_accessoryEntries);
    _accessoryEntries.clear();
    final menu = _menuEntry;
    final removeBackEntry = _takeBackEntry();
    _menuEntry = null;
    _activeMenuRoute = null;
    _scrub.cancel();
    if (entries.isNotEmpty || menu != null) {
      void cleanup() {
        for (final entry in entries) {
          if (entry.mounted) entry.remove();
        }
        // Completes the pending `showMenu` before its navigator goes away.
        _menuNavigator.currentState?.popUntil((Route<dynamic> r) => r.isFirst);
        if (menu != null && menu.mounted) menu.remove();
        removeBackEntry();
        _accessoryPainter.dispose();
      }

      if (WidgetsBinding.instance.schedulerPhase == SchedulerPhase.persistentCallbacks) {
        WidgetsBinding.instance.addPostFrameCallback((_) => cleanup());
      } else {
        cleanup();
      }
    } else {
      _accessoryPainter.dispose();
    }
    super.dispose();
  }

  void _scheduleProgrammaticDismiss() {
    if (!_menuOpen || _dismissRequested) return;
    final session = _menuSession;
    if (_pendingDismissSession == session) return;
    _pendingDismissSession = session;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _pendingDismissSession != session || _menuSession != session) return;
      _pendingDismissSession = null;
      _requestProgrammaticDismiss(session);
    });
  }

  void _requestProgrammaticDismiss(int session) {
    if (!_menuOpen || _dismissRequested || _menuSession != session) return;
    _dismissRequested = true;
    _removeAccessories();
    _menuNavigator.currentState?.popUntil((Route<dynamic> r) => r.isFirst);
  }

  /// Mounts the menu's navigator above the app's routes and waits until it is built. The system
  /// back button reaches it through a local history entry of the trigger's route.
  Future<NavigatorState?> _mountMenuNavigator(OverlayState overlayState) async {
    final themes = InheritedTheme.capture(from: context, to: overlayState.context);
    final entry = OverlayEntry(
      builder: (_) => themes.wrap(
        Navigator(
          key: _menuNavigator,
          onGenerateRoute: (RouteSettings settings) => PageRouteBuilder<void>(
            settings: settings,
            opaque: false,
            pageBuilder: (_, __, ___) => const IgnorePointer(child: SizedBox.expand()),
          ),
        ),
      ),
    );
    _menuEntry = entry;
    overlayState.insert(entry);
    final session = _menuSession;
    final back = LocalHistoryEntry(
      impliesAppBarDismissal: false,
      onRemove: () {
        if (_backEntry == null) return;
        _backEntry = null;
        _requestProgrammaticDismiss(session);
      },
    );
    _backEntry = back;
    _backRoute = ModalRoute.of(context)?..addLocalHistoryEntry(back);
    await WidgetsBinding.instance.endOfFrame;
    return _menuNavigator.currentState;
  }

  /// Forgets the back-button entry and returns what removes it from the trigger's route (which may
  /// be gone by then).
  VoidCallback _takeBackEntry() {
    final (back, route) = (_backEntry, _backRoute);
    _backEntry = null;
    _backRoute = null;
    return () {
      if (back != null && route != null && route.isActive) route.removeLocalHistoryEntry(back);
    };
  }

  /// Unmounts the menu's navigator once the last menu's exit animation is over.
  void _unmountMenuNavigator(Route<dynamic>? lastRoute) {
    final entry = _menuEntry;
    _menuEntry = null;
    _takeBackEntry()();
    if (entry == null) return;
    void remove() {
      if (entry.mounted) entry.remove();
    }

    if (lastRoute is TransitionRoute<dynamic>) {
      lastRoute.completed.whenComplete(remove);
    } else {
      remove();
    }
  }

  static Route<dynamic>? _peekTopRoute(NavigatorState nav) {
    Route<dynamic>? top;
    nav.popUntil((Route<dynamic> route) {
      top = route;
      return true;
    });
    return top;
  }

  void _removeAccessories() {
    _scrub.cancel();
    for (final entry in _accessoryEntries) {
      if (entry.mounted) {
        entry.remove();
      }
    }
    _accessoryEntries.clear();
  }

  static void _dispatch(NvCanvasController controller, int nodeId, int eventId, [int p0 = 0]) {
    controller.dispatch(<RuntimeEvent>[
      RuntimeEvent.table(
        ContextMenuTable.key,
        eventId,
        nodeId: nodeId,
        payload: <int>[p0, 0, 0, 0, 0, 0],
        timestampUs: DateTime.now().microsecondsSinceEpoch,
      ),
    ]);
  }

  static double _estimateMenuHeight(List<NvContextMenuItem> items, String title) {
    var h = nvContextMenuPaddingY * 2;
    if (title.isNotEmpty) h += 28.0;
    for (final it in items) {
      if (it.kind == nvMenuElementSeparator) {
        h += nvContextMenuSeparatorHeight;
      } else if (!it.isHidden) {
        h += nvContextMenuItemHeight;
      }
    }
    return math.max(h, nvContextMenuItemHeight);
  }

  ({double width, double height}) _measureAccessoryNode(int nodeId) {
    if (widget.controller.isDisposed) {
      return (width: nvContextMenuAccessoryFallbackWidth, height: nvContextMenuAccessoryFallbackHeight);
    }
    return widget.controller.withTree((t) {
      final idx = t.s.indexOf(nodeId);
      if (idx <= 0) {
        return (width: nvContextMenuAccessoryFallbackWidth, height: nvContextMenuAccessoryFallbackHeight);
      }
      final r = t.rectOf(idx);
      return (width: r.width, height: r.height);
    });
  }

  void _mountAccessories(
    OverlayState overlayState,
    RenderBox overlayBox,
    NvContextMenuOverlaySnapshot snapshot,
    Offset globalPos,
  ) {
    _removeAccessories();
    final accessories = snapshot.spec.accessories;
    if (accessories.isEmpty) return;

    final selfBox = context.findRenderObject() as RenderBox?;
    final anchorTopLeft = selfBox != null && selfBox.hasSize
        ? selfBox.localToGlobal(Offset.zero, ancestor: overlayBox)
        : snapshot.rect.topLeft;
    final anchorSize = (selfBox != null && selfBox.hasSize) ? selfBox.size : snapshot.rect.size;
    final previewRect = NvAccessoryRect(
      anchorTopLeft.dx,
      anchorTopLeft.dy,
      anchorSize.width,
      anchorSize.height,
    );

    final menuOrigin = overlayBox.globalToLocal(globalPos);
    final menuW = nvContextMenuMinWidth.clamp(120.0, nvContextMenuMaxWidth);
    final menuH = _estimateMenuHeight(snapshot.spec.items, snapshot.spec.title);
    final menuRect = NvAccessoryRect(menuOrigin.dx, menuOrigin.dy, menuW, menuH);
    final viewport = NvAccessoryRect(0.0, 0.0, overlayBox.size.width, overlayBox.size.height);

    final sizes = <({double width, double height})>[
      for (final acc in accessories) _measureAccessoryNode(acc.nodeId),
    ];
    final rects = nvComputeAccessoryRects(
      accessories,
      sizes,
      previewRect: previewRect,
      menuRect: menuRect,
      viewport: viewport,
      isRtl: snapshot.isRtl,
    );

    for (var i = 0; i < accessories.length; i++) {
      final acc = accessories[i];
      final r = rects[i];
      final target = (acc.location == NvAccessoryLocation.preview && !previewRect.isEmpty)
          ? previewRect
          : menuRect;
      final resolvedEdge = nvResolveAccessoryEdge(acc.edge, target, viewport);
      final entry = OverlayEntry(
        builder: (BuildContext ctx) => Positioned(
          left: r.x,
          top: r.y,
          width: r.width,
          height: r.height,
          child: IgnorePointer(
            ignoring: !acc.interactive,
            child: NvAccessorySurface(
              controller: widget.controller,
              painter: _accessoryPainter,
              accessory: acc,
              resolvedEdge: resolvedEdge,
              isRtl: snapshot.isRtl,
            ),
          ),
        ),
      );
      _accessoryEntries.add(entry);
      overlayState.insert(entry);
    }
  }

  Future<void> _openMenu(Offset globalPos) async {
    if (_menuOpen || !_enabled) return;
    final overlayState = Overlay.maybeOf(context);
    final overlayBox = overlayState?.context.findRenderObject() as RenderBox?;
    if (overlayState == null || overlayBox == null) return;

    final snapshot = widget.snapshot;
    final controller = widget.controller;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final destructiveColor = nvColor(nvContextMenuDestructiveRgba(dark: isDark));
    final subtitleColor = nvColor(nvContextMenuSubtitleRgba(dark: isDark));

    _menuSession++;
    _pendingDismissSession = null;
    _menuOpen = true;
    _dismissRequested = false;
    _activeMenuRoute = null;
    Route<dynamic>? lastRoute;
    _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillOpen);

    final stack = <({String title, List<NvContextMenuItem> items, NvMenuElementSize preferredElementSize})>[
      (
        title: snapshot.spec.title,
        items: snapshot.spec.items,
        preferredElementSize: snapshot.spec.preferredElementSize,
      ),
    ];
    final requestedDeferred = <int>{};
    var didEmitOpen = false;

    try {
      final navigator = await _mountMenuNavigator(overlayState);
      while (navigator != null && stack.isNotEmpty && mounted && !_dismissRequested) {
        final curSnap = widget.snapshot;
        final level = stack.last;
        final entries = <PopupMenuEntry<Object>>[];
        if (stack.length > 1) {
          entries.add(const NvPopupMenuItem(
            value: _backAction,
            child: Text('\u2039 Back', style: TextStyle(fontWeight: FontWeight.w600)),
          ));
          entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
        } else if (level.title.isNotEmpty) {
          entries.add(PopupMenuItem<Object>(
            enabled: false,
            height: 28,
            child: Text(level.title, style: TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: subtitleColor)),
          ));
        }

        nvBuildPopupMenuEntries(
          entries: entries,
          src: level.items,
          deferred: curSnap.deferred,
          destructiveColor: destructiveColor,
          subtitleColor: subtitleColor,
          preferredElementSize: level.preferredElementSize,
          depth: 0,
          visited: <int>{},
          onRequestDeferred: (int defId) {
            if (requestedDeferred.add(defId)) {
              _dispatch(controller, curSnap.nodeId, ContextMenuTable.eventDeferredRequest, defId);
            }
          },
        );
        if (!didEmitOpen) {
          didEmitOpen = true;
          _dispatch(controller, curSnap.nodeId, ContextMenuTable.eventDidOpen);
        }

        final position = RelativeRect.fromRect(
          Rect.fromLTWH(globalPos.dx, globalPos.dy, 1, 1),
          Offset.zero & overlayBox.size,
        );
        if (!mounted) break;
        final routeBefore = _peekTopRoute(navigator);
        final menuFuture =
            showMenu<Object>(context: navigator.overlay!.context, position: position, items: entries);
        final routeAfter = _peekTopRoute(navigator);
        _activeMenuRoute =
            (routeAfter != null && !identical(routeAfter, routeBefore)) ? routeAfter : null;
        lastRoute = _activeMenuRoute;
        _mountAccessories(overlayState, overlayBox, curSnap, globalPos);
        if (_held case final held?) _scrub.begin(held);
        final chosen = await menuFuture;
        _activeMenuRoute = null;
        _removeAccessories();

        if (_dismissRequested) break;
        if (identical(chosen, _backAction)) {
          stack.removeLast();
          continue;
        }
        if (chosen is NvContextMenuItem) {
          if (chosen.kind == nvMenuElementSubmenu) {
            final nextSize = chosen.preferredElementSize != NvMenuElementSize.defaultSize
                ? chosen.preferredElementSize
                : level.preferredElementSize;
            stack.add((title: chosen.title, items: chosen.children, preferredElementSize: nextSize));
            continue;
          }
          if (chosen.kind == nvMenuElementAction) {
            _dispatch(controller, curSnap.nodeId, ContextMenuTable.eventAction, chosen.id);
            if (chosen.keepsMenuPresented) continue;
          }
        }
        break;
      }
    } finally {
      _removeAccessories();
      _activeMenuRoute = null;
      _pendingDismissSession = null;
      _unmountMenuNavigator(lastRoute);
      _menuOpen = false;
      _dismissRequested = false;
      if (!controller.isDisposed) {
        _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillClose);
        _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDidClose);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_enabled) {
      return const IgnorePointer(ignoring: true, child: SizedBox.expand());
    }
    final detector = Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (PointerDownEvent e) {
        if (_held == null) {
          _held = e;
        } else {
          _scrub.secondPointer(e);
        }
      },
      onPointerMove: (PointerMoveEvent e) {
        if (e.pointer == _held?.pointer) _held = e;
        _scrub.move(e);
      },
      onPointerUp: (PointerUpEvent e) {
        if (e.pointer == _held?.pointer) _held = null;
        _scrub.up(e);
      },
      onPointerCancel: (PointerCancelEvent e) {
        if (e.pointer != _held?.pointer) return;
        _held = null;
        _scrub.cancel();
      },
      child: GestureDetector(
        behavior: HitTestBehavior.translucent,
        onSecondaryTapDown: (TapDownDetails d) => _openMenu(d.globalPosition),
        onLongPressStart: (LongPressStartDetails d) {
          // A held primary mouse button is a drag or a slow click, not a menu request.
          if (_held?.kind != PointerDeviceKind.mouse) _openMenu(d.globalPosition);
        },
        child: const SizedBox.expand(),
      ),
    );
    if (widget.snapshot.label.isNotEmpty) {
      return Semantics(label: widget.snapshot.label, child: detector);
    }
    return detector;
  }
}
