/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.context_menu`: attaches
/// secondary-click (`onSecondaryTapDown`) and touch long-press (`onLongPressStart`) triggers
/// over any live scene node, presenting a Material [showMenu] popup with nested submenus,
/// Back navigation, tri-state checkmarks, destructive styling, subtitles, floating
/// `MenuAccessory` [OverlayEntry]s, programmatic `dismiss_revision` handling, and
/// `ContextMenuTable` event dispatch.
library;

import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'accessory_surface.dart';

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
  NavigatorState? _activeNavigator;
  Route<dynamic>? _activeMenuRoute;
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
    final nav = _activeNavigator;
    final route = _activeMenuRoute;
    _activeNavigator = null;
    _activeMenuRoute = null;
    if (entries.isNotEmpty || (route != null && route.isActive)) {
      void cleanup() {
        for (final entry in entries) {
          if (entry.mounted) entry.remove();
        }
        _dismissMenuRoute(nav, route);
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
    final nav = _activeNavigator;
    final route = _activeMenuRoute;
    _activeMenuRoute = null;
    _activeNavigator = null;
    _dismissMenuRoute(nav, route);
  }

  static Route<dynamic>? _peekTopRoute(NavigatorState nav) {
    Route<dynamic>? top;
    nav.popUntil((Route<dynamic> route) {
      top = route;
      return true;
    });
    return top;
  }

  static void _dismissMenuRoute(NavigatorState? nav, Route<dynamic>? route) {
    if (nav == null || !nav.mounted || route == null || !route.isActive) return;
    if (route.isCurrent) {
      nav.pop();
    } else {
      nav.removeRoute(route);
    }
  }

  void _removeAccessories() {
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
    final navigator = Navigator.of(context);
    _activeNavigator = navigator;
    _activeMenuRoute = null;
    _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillOpen);

    final stack = <({String title, List<NvContextMenuItem> items})>[
      (title: snapshot.spec.title, items: snapshot.spec.items),
    ];
    final requestedDeferred = <int>{};
    var didEmitOpen = false;

    try {
      while (stack.isNotEmpty && mounted && !_dismissRequested) {
        final curSnap = widget.snapshot;
        final level = stack.last;
        final entries = <PopupMenuEntry<Object>>[];
        if (stack.length > 1) {
          entries.add(const PopupMenuItem<Object>(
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

        void appendItems(List<NvContextMenuItem> src, int depth, Set<int> visited) {
          if (depth > nvContextMenuMaxDepth) return;
          for (final it in src) {
            if (it.kind == nvMenuElementSeparator) {
              entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
            } else if (it.kind == nvMenuElementDeferred) {
              if (visited.contains(it.id)) continue;
              final resolved = curSnap.deferred.entries[it.id];
              if (resolved != null) {
                visited.add(it.id);
                appendItems(resolved, depth + 1, visited);
                visited.remove(it.id);
              } else {
                entries.add(PopupMenuItem<Object>(
                  enabled: false,
                  child: Text('Loading\u2026', style: TextStyle(color: subtitleColor)),
                ));
                if (requestedDeferred.add(it.id)) {
                  _dispatch(controller, curSnap.nodeId, ContextMenuTable.eventDeferredRequest, it.id);
                }
              }
            } else if (it.kind == nvMenuElementAction) {
              if (it.isHidden) continue;
              final fg = it.isDestructive ? destructiveColor : null;
              final marker = switch (it.state) {
                NvMenuItemState.on => '\u2713',
                NvMenuItemState.mixed => '\u2212',
                NvMenuItemState.off => '',
              };
              entries.add(PopupMenuItem<Object>(
                value: it,
                enabled: !it.isDisabled,
                child: Row(
                  children: <Widget>[
                    SizedBox(width: 18, child: Text(marker, style: TextStyle(color: fg))),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        mainAxisSize: MainAxisSize.min,
                        children: <Widget>[
                          Text(it.title, style: TextStyle(color: fg)),
                          if (it.subtitle.isNotEmpty)
                            Text(it.subtitle, style: TextStyle(fontSize: 12, color: subtitleColor)),
                        ],
                      ),
                    ),
                  ],
                ),
              ));
            } else if (it.kind == nvMenuElementSubmenu) {
              if (it.isDisplayInline) {
                entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
                if (it.title.isNotEmpty) {
                  entries.add(PopupMenuItem<Object>(
                    enabled: false,
                    height: 24,
                    child: Text(it.title, style: TextStyle(fontSize: 11, fontWeight: FontWeight.w600, color: subtitleColor)),
                  ));
                }
                appendItems(it.children, depth + 1, visited);
                entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
              } else {
                final fg = it.isDestructive ? destructiveColor : null;
                entries.add(PopupMenuItem<Object>(
                  value: it,
                  child: Row(
                    children: <Widget>[
                      const SizedBox(width: 18),
                      Expanded(child: Text(it.title, style: TextStyle(color: fg))),
                      Text('\u25B8', style: TextStyle(color: fg)),
                    ],
                  ),
                ));
              }
            }
          }
        }

        appendItems(level.items, 0, <int>{});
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
        final menuFuture = showMenu<Object>(context: context, position: position, items: entries);
        final routeAfter = _peekTopRoute(navigator);
        _activeMenuRoute =
            (routeAfter != null && !identical(routeAfter, routeBefore)) ? routeAfter : null;
        _mountAccessories(overlayState, overlayBox, curSnap, globalPos);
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
            stack.add((title: chosen.title, items: chosen.children));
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
      _activeNavigator = null;
      _pendingDismissSession = null;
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
    final detector = GestureDetector(
      behavior: HitTestBehavior.translucent,
      onSecondaryTapDown: (TapDownDetails d) => _openMenu(d.globalPosition),
      onLongPressStart: (LongPressStartDetails d) => _openMenu(d.globalPosition),
      child: const SizedBox.expand(),
    );
    if (widget.snapshot.label.isNotEmpty) {
      return Semantics(label: widget.snapshot.label, child: detector);
    }
    return detector;
  }
}
