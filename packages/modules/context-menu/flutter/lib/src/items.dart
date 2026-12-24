/// Material popup menu item builders for `nv.context_menu`, supporting `NvMenuElementSize`
/// compact horizontal (`small`) and 2-up (`medium`) inline action grids plus packed-`Rgba`
/// `iconColor` tinting.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'scrub_targets.dart';

/// Resolves the tinted icon [Color] for [item], unpacking engine `Rgba` (`r | g<<8 | b<<16 | a<<24`).
Color? nvResolveMenuIconColor(NvContextMenuItem item, Color destructiveColor) {
  if (item.iconColor != null) return nvColor(item.iconColor!);
  if (item.isDestructive) return destructiveColor;
  return null;
}

/// Maps an icon name (SF Symbol or generic name) to a Material [IconData] for Flutter menus.
IconData? nvResolveMenuIconData(String name) {
  if (name.isEmpty) return null;
  return switch (name) {
    'pin' || 'pin.fill' => Icons.push_pin_outlined,
    'doc.on.doc' || 'copy' || 'content_copy' => Icons.content_copy_outlined,
    'square.and.arrow.up' || 'share' => Icons.share_outlined,
    'list.bullet' || 'list' => Icons.format_list_bulleted,
    'link' => Icons.link,
    'doc.text' || 'document' || 'description' => Icons.description_outlined,
    'clock' || 'schedule' || 'history' => Icons.schedule,
    'trash' || 'trash.fill' || 'delete' => Icons.delete_outline,
    'star' || 'star.fill' => Icons.star_outline,
    'heart' || 'heart.fill' => Icons.favorite_outline,
    'pencil' || 'edit' => Icons.edit_outlined,
    'plus' || 'add' => Icons.add,
    'minus' || 'remove' => Icons.remove,
    'magnifyingglass' || 'search' => Icons.search,
    'gear' || 'gearshape' || 'settings' => Icons.settings_outlined,
    'info.circle' || 'info' => Icons.info_outline,
    'checkmark' || 'check' => Icons.check,
    'xmark' || 'close' => Icons.close,
    'folder' => Icons.folder_outlined,
    'arrow.uturn.backward' || 'undo' => Icons.undo,
    'arrow.uturn.forward' || 'redo' => Icons.redo,
    'bookmark' || 'bookmark.fill' => Icons.bookmark_border,
    'eye' => Icons.visibility_outlined,
    'eye.slash' => Icons.visibility_off_outlined,
    'lock' => Icons.lock_outline,
    'lock.open' => Icons.lock_open_outlined,
    'bell' => Icons.notifications_none,
    'tag' => Icons.label_outline,
    'scissors' || 'cut' => Icons.content_cut,
    'doc.on.clipboard' || 'paste' => Icons.content_paste,
    _ => Icons.circle,
  };
}

/// Custom [PopupMenuEntry] rendering compact horizontal (`small`) or 2-up (`medium`) action tiles.
final class NvCompactActionGroupEntry extends PopupMenuEntry<Object> {
  const NvCompactActionGroupEntry({
    super.key,
    required this.actions,
    required this.elementSize,
    required this.destructiveColor,
    required this.subtitleColor,
  });

  final List<NvContextMenuItem> actions;
  final NvMenuElementSize elementSize;
  final Color destructiveColor;
  final Color subtitleColor;

  int get _columns => elementSize == NvMenuElementSize.small ? 4 : 2;
  int get _rowCount => actions.isEmpty ? 0 : (actions.length + _columns - 1) ~/ _columns;

  @override
  double get height => _rowCount * (elementSize == NvMenuElementSize.small ? 54.0 : 58.0);

  @override
  bool represents(Object? value) => false;

  @override
  State<NvCompactActionGroupEntry> createState() => _NvCompactActionGroupEntryState();
}

final class _NvCompactActionGroupEntryState extends State<NvCompactActionGroupEntry> {
  @override
  Widget build(BuildContext context) {
    final compact = widget.elementSize == NvMenuElementSize.small;
    final cols = widget._columns;
    final rows = <Widget>[];
    for (var start = 0; start < widget.actions.length; start += cols) {
      final end = (start + cols < widget.actions.length) ? start + cols : widget.actions.length;
      final slice = widget.actions.sublist(start, end);
      final tiles = <Widget>[];
      for (var i = 0; i < slice.length; i++) {
        if (i > 0) tiles.add(const SizedBox(width: 6));
        tiles.add(Expanded(child: _buildTile(context, slice[i], compact)));
      }
      if (!compact && slice.length < cols) {
        for (var i = slice.length; i < cols; i++) {
          tiles.add(const SizedBox(width: 6));
          tiles.add(const Expanded(child: SizedBox.shrink()));
        }
      }
      rows.add(
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: tiles,
          ),
        ),
      );
    }
    return Column(mainAxisSize: MainAxisSize.min, children: rows);
  }

  Widget _buildTile(BuildContext context, NvContextMenuItem action, bool compact) {
    final fg = action.isDestructive ? widget.destructiveColor : null;
    final iconColor = nvResolveMenuIconColor(action, widget.destructiveColor);
    final iconData = nvResolveMenuIconData(action.icon);
    final disabled = action.isDisabled;
    final statePrefix = switch (action.state) {
      NvMenuItemState.on => '\u2713 ',
      NvMenuItemState.mixed => '\u2212 ',
      NvMenuItemState.off => '',
    };

    Widget body = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: <Widget>[
          if (iconData != null)
            Icon(iconData, size: 18, color: iconColor)
          else if (action.state != NvMenuItemState.off)
            Text(statePrefix.trim(), style: TextStyle(fontSize: 14, color: fg)),
          if (iconData != null || action.state != NvMenuItemState.off) const SizedBox(height: 2),
          Text(
            iconData != null && action.state != NvMenuItemState.off
                ? '$statePrefix${action.title}'
                : action.title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            textAlign: TextAlign.center,
            style: TextStyle(fontSize: compact ? 11 : 12, fontWeight: FontWeight.w500, color: fg),
          ),
          if (!compact && action.subtitle.isNotEmpty)
            Text(
              action.subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              textAlign: TextAlign.center,
              style: TextStyle(fontSize: 10, color: widget.subtitleColor),
            ),
        ],
      ),
    );
    if (disabled) {
      body = Opacity(opacity: nvContextMenuDisabledAlpha, child: body);
    }
    final radius = BorderRadius.circular(8);
    if (disabled) return InkWell(borderRadius: radius, child: body);
    void choose() => Navigator.pop(context, action);
    return NvScrubRowTarget(
      onActivate: choose,
      borderRadius: radius,
      child: InkWell(borderRadius: radius, onTap: choose, child: body),
    );
  }
}

/// Appends [PopupMenuEntry] rows for [src] into [entries], honoring `small`/`medium` compact
/// inline layouts, `iconColor`, check states, subtitles, and deferred resolution.
void nvBuildPopupMenuEntries({
  required List<PopupMenuEntry<Object>> entries,
  required List<NvContextMenuItem> src,
  required NvContextMenuDeferred deferred,
  required Color destructiveColor,
  required Color subtitleColor,
  required NvMenuElementSize preferredElementSize,
  required int depth,
  required Set<int> visited,
  required void Function(int deferredId) onRequestDeferred,
}) {
  if (depth > nvContextMenuMaxDepth) return;
  final useCompact =
      preferredElementSize == NvMenuElementSize.small || preferredElementSize == NvMenuElementSize.medium;
  final batch = <NvContextMenuItem>[];

  void flushBatch() {
    if (batch.isEmpty) return;
    entries.add(
      NvCompactActionGroupEntry(
        actions: List<NvContextMenuItem>.of(batch),
        elementSize: preferredElementSize,
        destructiveColor: destructiveColor,
        subtitleColor: subtitleColor,
      ),
    );
    batch.clear();
  }

  void appendSingle(NvContextMenuItem it) {
    if (it.kind == nvMenuElementSeparator) {
      entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
    } else if (it.kind == nvMenuElementDeferred) {
      if (visited.contains(it.id)) return;
      final resolved = deferred.entries[it.id];
      if (resolved != null) {
        visited.add(it.id);
        nvBuildPopupMenuEntries(
          entries: entries,
          src: resolved,
          deferred: deferred,
          destructiveColor: destructiveColor,
          subtitleColor: subtitleColor,
          preferredElementSize: preferredElementSize,
          depth: depth + 1,
          visited: visited,
          onRequestDeferred: onRequestDeferred,
        );
        visited.remove(it.id);
      } else {
        entries.add(
          PopupMenuItem<Object>(
            enabled: false,
            child: Text('Loading\u2026', style: TextStyle(color: subtitleColor)),
          ),
        );
        onRequestDeferred(it.id);
      }
    } else if (it.kind == nvMenuElementAction) {
      if (it.isHidden) return;
      final fg = it.isDestructive ? destructiveColor : null;
      final iconColor = nvResolveMenuIconColor(it, destructiveColor);
      final iconData = nvResolveMenuIconData(it.icon);
      final marker = switch (it.state) {
        NvMenuItemState.on => '\u2713',
        NvMenuItemState.mixed => '\u2212',
        NvMenuItemState.off => '',
      };
      final hasState = it.state != NvMenuItemState.off;
      entries.add(
        NvPopupMenuItem(
          value: it,
          enabled: !it.isDisabled,
          child: Row(
            children: <Widget>[
              if (hasState)
                SizedBox(width: 18, child: Text(marker, style: TextStyle(color: fg)))
              else if (iconData != null)
                SizedBox(width: 22, child: Icon(iconData, size: 18, color: iconColor))
              else
                const SizedBox(width: 18),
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
              if (hasState && iconData != null) ...<Widget>[
                const SizedBox(width: 8),
                Icon(iconData, size: 18, color: iconColor),
              ],
            ],
          ),
        ),
      );
    } else if (it.kind == nvMenuElementSubmenu) {
      if (it.isDisplayInline) {
        final sectionSize = it.preferredElementSize != NvMenuElementSize.defaultSize
            ? it.preferredElementSize
            : preferredElementSize;
        entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
        if (it.title.isNotEmpty) {
          entries.add(
            PopupMenuItem<Object>(
              enabled: false,
              height: 24,
              child: Text(
                it.title,
                style: TextStyle(fontSize: 11, fontWeight: FontWeight.w600, color: subtitleColor),
              ),
            ),
          );
        }
        nvBuildPopupMenuEntries(
          entries: entries,
          src: it.children,
          deferred: deferred,
          destructiveColor: destructiveColor,
          subtitleColor: subtitleColor,
          preferredElementSize: sectionSize,
          depth: depth + 1,
          visited: visited,
          onRequestDeferred: onRequestDeferred,
        );
        entries.add(PopupMenuDivider(height: nvContextMenuSeparatorHeight));
      } else {
        final fg = it.isDestructive ? destructiveColor : null;
        final iconColor = nvResolveMenuIconColor(it, destructiveColor);
        final iconData = nvResolveMenuIconData(it.icon);
        entries.add(
          NvPopupMenuItem(
            value: it,
            child: Row(
              children: <Widget>[
                if (iconData != null)
                  SizedBox(width: 22, child: Icon(iconData, size: 18, color: iconColor))
                else
                  const SizedBox(width: 18),
                Expanded(child: Text(it.title, style: TextStyle(color: fg))),
                Text('\u25B8', style: TextStyle(color: fg)),
              ],
            ),
          ),
        );
      }
    }
  }

  for (final it in src) {
    if (useCompact && it.kind == nvMenuElementAction) {
      if (!it.isHidden) batch.add(it);
    } else if (useCompact &&
        it.kind == nvMenuElementDeferred &&
        !visited.contains(it.id) &&
        deferred.entries.containsKey(it.id)) {
      final resolved = deferred.entries[it.id]!;
      visited.add(it.id);
      for (final child in resolved) {
        if (child.kind == nvMenuElementAction) {
          if (!child.isHidden) batch.add(child);
        } else {
          flushBatch();
          appendSingle(child);
        }
      }
      visited.remove(it.id);
    } else {
      flushBatch();
      appendSingle(it);
    }
  }
  flushBatch();
}
