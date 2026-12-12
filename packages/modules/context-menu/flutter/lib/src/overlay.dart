/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.context_menu`: attaches
/// secondary-click (`onSecondaryTapDown`) and touch long-press (`onLongPressStart`) triggers
/// over any live scene node, presenting a Material [showMenu] popup with nested submenus,
/// Back navigation, tri-state checkmarks, destructive styling, subtitles, and `ContextMenuTable`
/// event dispatch.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

bool _isPointerEventsNone(NvSceneTree tree, int index) {
  final inter = tree.interaction;
  if (inter == null || index <= 0) return false;
  final s = tree.s;
  final cap = s.nodeCapacity;
  for (var cur = index, steps = 0; cur > 0 && steps < cap; steps++) {
    final ir = s.rowOf(inter, cur);
    if (ir >= 0) {
      final pe = inter.optEnumValue(ir, InteractionTable.pointerEvents);
      if (pe != null) return pe == NvPointerEvents.none;
    }
    final parentId = s.parentId(cur);
    cur = parentId == 0 ? 0 : s.indexOf(parentId);
  }
  return false;
}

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
  });

  final NvContextMenuSpec spec;
  final NvContextMenuDeferred deferred;
  final String label;
  final bool pointerEventsNone;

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
      other.pointerEventsNone == pointerEventsNone;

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
    final labelId = table.u32(row, ContextMenuTable.label);
    final label = tree.s.text(labelId);
    final specId = table.u32(row, ContextMenuTable.spec);
    final defId = table.u32(row, ContextMenuTable.deferredResolution);
    final pointerEventsNone = _isPointerEventsNone(tree, index);

    var spec = NvContextMenuSpec.empty;
    if (specId != 0 && resources != null) {
      final raw = resources.resource(specId, kind: ContextMenuTable.specResourceKind);
      if (raw != null) {
        spec = NvContextMenuCodec.decodeSpec(raw) ?? NvContextMenuSpec.empty;
      }
    }
    var deferred = NvContextMenuDeferred.empty;
    if (defId != 0 && resources != null) {
      final raw = resources.resource(defId, kind: ContextMenuTable.deferredResolutionResourceKind);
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
    );
  }

  @override
  Widget buildOverlay(
    BuildContext context,
    NvCanvasController controller,
    NvContextMenuOverlaySnapshot snapshot,
  ) {
    final enabled =
        snapshot.visible && !snapshot.disabled && !snapshot.pointerEventsNone && snapshot.spec.items.isNotEmpty;
    if (!enabled) {
      return const IgnorePointer(ignoring: true, child: SizedBox.expand());
    }
    final detector = GestureDetector(
      behavior: HitTestBehavior.translucent,
      onSecondaryTapDown: (TapDownDetails d) => _openMenu(context, controller, snapshot, d.globalPosition),
      onLongPressStart: (LongPressStartDetails d) => _openMenu(context, controller, snapshot, d.globalPosition),
      child: const SizedBox.expand(),
    );
    if (snapshot.label.isNotEmpty) {
      return Semantics(label: snapshot.label, child: detector);
    }
    return detector;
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

  static Future<void> _openMenu(
    BuildContext context,
    NvCanvasController controller,
    NvContextMenuOverlaySnapshot snapshot,
    Offset globalPos,
  ) async {
    final overlay = Overlay.maybeOf(context)?.context.findRenderObject() as RenderBox?;
    if (overlay == null) return;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final destructiveColor = nvColor(nvContextMenuDestructiveRgba(dark: isDark));
    final subtitleColor = nvColor(nvContextMenuSubtitleRgba(dark: isDark));

    _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillOpen);

    final stack = <({String title, List<NvContextMenuItem> items})>[
      (title: snapshot.spec.title, items: snapshot.spec.items),
    ];
    final requestedDeferred = <int>{};
    var didEmitOpen = false;

    while (stack.isNotEmpty && context.mounted) {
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
            final resolved = snapshot.deferred.entries[it.id];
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
                _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDeferredRequest, it.id);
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
        _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDidOpen);
      }

      final position = RelativeRect.fromRect(
        Rect.fromLTWH(globalPos.dx, globalPos.dy, 1, 1),
        Offset.zero & overlay.size,
      );
      final chosen = await showMenu<Object>(context: context, position: position, items: entries);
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
          _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventAction, chosen.id);
        }
      }
      break;
    }

    _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillClose);
    _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDidClose);
  }
}
