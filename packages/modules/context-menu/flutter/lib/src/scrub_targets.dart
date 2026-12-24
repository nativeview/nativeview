/// What a held pointer can be released on while a context menu is open: menu rows and accessory
/// surfaces, found through Flutter's own hit test of the live widgets.
library;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Resolves the node a tap at a global position would press.
abstract interface class NvScrubSurface {
  int nodeAtGlobal(Offset global);
}

/// The row or accessory node under [global] in [viewId]'s view, topmost first.
NvScrubHit? nvScrubHitTest(int viewId, Offset global) {
  final result = HitTestResult();
  RendererBinding.instance.hitTestInView(result, global, viewId);
  for (final entry in result.path) {
    final target = entry.target;
    if (target is! RenderMetaData) continue;
    final data = target.metaData;
    if (data is NvScrubRow) return data;
    if (data is NvScrubSurface) {
      final node = data.nodeAtGlobal(global);
      return node == 0 ? null : NvScrubNode(node);
    }
  }
  return null;
}

/// Makes [child], an enabled menu row, a scrub target showing the theme's hover highlight.
final class NvScrubRowTarget extends StatefulWidget {
  const NvScrubRowTarget({super.key, required this.onActivate, required this.child, this.borderRadius});

  final VoidCallback onActivate;
  final Widget child;
  final BorderRadius? borderRadius;

  @override
  State<NvScrubRowTarget> createState() => _NvScrubRowTargetState();
}

final class _NvScrubRowTargetState extends State<NvScrubRowTarget> implements NvScrubRow {
  bool _scrubbed = false;

  @override
  set scrubbed(bool value) {
    if (mounted) setState(() => _scrubbed = value);
  }

  @override
  void commit() {
    if (mounted) widget.onActivate();
  }

  @override
  Widget build(BuildContext context) => MetaData(
        metaData: this,
        child: DecoratedBox(
          position: DecorationPosition.foreground,
          decoration: BoxDecoration(
            color: _scrubbed ? Theme.of(context).hoverColor : null,
            borderRadius: widget.borderRadius,
          ),
          child: widget.child,
        ),
      );
}

/// A [PopupMenuItem] that is also a scrub target while enabled.
final class NvPopupMenuItem extends PopupMenuItem<Object> {
  const NvPopupMenuItem({super.key, super.value, super.enabled, required super.child});

  @override
  PopupMenuItemState<Object, NvPopupMenuItem> createState() => _NvPopupMenuItemState();
}

final class _NvPopupMenuItemState extends PopupMenuItemState<Object, NvPopupMenuItem> {
  @override
  Widget build(BuildContext context) {
    final row = super.build(context);
    return widget.enabled ? NvScrubRowTarget(onActivate: handleTap, child: row) : row;
  }
}
