/// Pluggable interactive Flutter [NvTableOverlay] leaf for `nv.context_menu`: attaches
/// secondary-click (`onSecondaryTapDown`) and touch long-press (`onLongPressStart`) triggers
/// over any live scene node, presenting a Material [showMenu] popup with nested submenus,
/// tri-state checkmarks, destructive styling, subtitles, and `ContextMenuTable` event dispatch.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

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
      other.spec.title == spec.title &&
      other.spec.items.length == spec.items.length &&
      other.deferred.revision == deferred.revision &&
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
        spec.title,
        spec.items.length,
        deferred.revision,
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
      pointerEventsNone: false,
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
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onSecondaryTapDown: (TapDownDetails d) => _openMenu(context, controller, snapshot, d.globalPosition),
      onLongPressStart: (LongPressStartDetails d) => _openMenu(context, controller, snapshot, d.globalPosition),
      child: const SizedBox.expand(),
    );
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
    Offset globalPos, {
    List<NvContextMenuItem>? levelItems,
    String? levelTitle,
    bool emitLifecycle = true,
  }) async {
    final overlay = Overlay.maybeOf(context)?.context.findRenderObject() as RenderBox?;
    if (overlay == null) return;
    final items = levelItems ?? snapshot.spec.items;
    final title = levelTitle ?? snapshot.spec.title;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final destructiveColor = nvColor(
      isDark ? NvContextMenuPolicy.contextMenuDarkDestructiveRgba : NvContextMenuPolicy.contextMenuDestructiveRgba,
    );
    final subtitleColor = nvColor(
      isDark ? NvContextMenuPolicy.contextMenuDarkSubtitleRgba : NvContextMenuPolicy.contextMenuSubtitleRgba,
    );

    if (emitLifecycle) {
      _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillOpen);
    }

    final entries = <PopupMenuEntry<Object>>[];
    if (title.isNotEmpty) {
      entries.add(PopupMenuItem<Object>(
        enabled: false,
        height: 28,
        child: Text(title, style: TextStyle(fontSize: 12, fontWeight: FontWeight.w600, color: subtitleColor)),
      ));
    }

    void appendItems(List<NvContextMenuItem> src) {
      for (final it in src) {
        if (it.kind == nvMenuElementSeparator) {
          entries.add(const PopupMenuDivider(height: 9));
        } else if (it.kind == nvMenuElementDeferred) {
          final resolved = snapshot.deferred.entries[it.id];
          if (resolved != null) {
            appendItems(resolved);
          } else {
            entries.add(PopupMenuItem<Object>(
              enabled: false,
              child: Text('Loading\u2026', style: TextStyle(color: subtitleColor)),
            ));
            _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDeferredRequest, it.id);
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
            entries.add(const PopupMenuDivider(height: 9));
            if (it.title.isNotEmpty) {
              entries.add(PopupMenuItem<Object>(
                enabled: false,
                height: 24,
                child: Text(it.title, style: TextStyle(fontSize: 11, fontWeight: FontWeight.w600, color: subtitleColor)),
              ));
            }
            appendItems(it.children);
            entries.add(const PopupMenuDivider(height: 9));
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

    appendItems(items);
    if (emitLifecycle) {
      _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDidOpen);
    }

    final position = RelativeRect.fromRect(
      Rect.fromLTWH(globalPos.dx, globalPos.dy, 1, 1),
      Offset.zero & overlay.size,
    );
    final chosen = await showMenu<Object>(context: context, position: position, items: entries);
    if (chosen is NvContextMenuItem) {
      if (chosen.kind == nvMenuElementSubmenu && context.mounted) {
        await _openMenu(
          context,
          controller,
          snapshot,
          globalPos,
          levelItems: chosen.children,
          levelTitle: chosen.title,
          emitLifecycle: false,
        );
      } else if (chosen.kind == nvMenuElementAction) {
        _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventAction, chosen.id);
      }
    }
    if (emitLifecycle) {
      _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventWillClose);
      _dispatch(controller, snapshot.nodeId, ContextMenuTable.eventDidClose);
    }
  }
}
