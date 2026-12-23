/// Live painted + interactive surface hosting one [NvContextMenuAccessory] node subtree.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Live painted + interactive surface hosting one [NvContextMenuAccessory] node subtree.
final class NvAccessorySurface extends StatelessWidget {
  const NvAccessorySurface({
    super.key,
    required this.controller,
    required this.painter,
    required this.accessory,
  });

  final NvCanvasController controller;
  final NvScenePainter painter;
  final NvContextMenuAccessory accessory;

  static int _hitSubtree(NvSceneTree tree, int index, Offset scenePoint, NvTreeWalk walk) {
    if (!walk.enter(index) || tree.isDisplayNone(index)) return 0;
    final rect = tree.rectOf(index);
    final kids = tree.paintOrder(index);
    final childPoint = scenePoint + tree.scrollShift(index);
    for (var i = kids.length - 1; i >= 0; i--) {
      final hit = _hitSubtree(tree, kids[i], childPoint, walk);
      if (hit != 0) return hit;
    }
    if (rect.contains(scenePoint)) {
      return tree.s.nodeId(index);
    }
    return 0;
  }

  void _handleTap(Offset localPosition) {
    if (!accessory.interactive || controller.isDisposed) return;
    final target = controller.withTree((t) {
      final idx = t.s.indexOf(accessory.nodeId);
      if (idx <= 0) return 0;
      final origin = t.rectOf(idx).topLeft;
      final scenePt = origin + localPosition;
      final walk = t.walk();
      final hit = _hitSubtree(t, idx, scenePt, walk);
      if (hit == 0) return 0;
      // Walk up from hit to accessory root to find the nearest press-subscribed node.
      var curIdx = t.s.indexOf(hit);
      while (curIdx > 0) {
        final curId = t.s.nodeId(curIdx);
        final ir = t.s.rowOf(t.interaction, curIdx);
        if (ir >= 0 && !t.interaction!.boolean(ir, InteractionTable.disabled)) {
          final events = t.interaction!.eventMask(ir, InteractionTable.eventsWord);
          if ((events & NvInteractionEventSet.press) != 0) return curId;
        }
        if (curIdx == idx) break;
        curIdx = t.s.indexOf(t.s.parentId(curIdx));
      }
      return hit;
    });
    if (target != 0) {
      final ts = DateTime.now().microsecondsSinceEpoch;
      controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.press(target, localPosition.dx, localPosition.dy, timestampUs: ts),
      ]);
    }
  }

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
    final painted = ListenableBuilder(
      listenable: controller,
      builder: (BuildContext _, Widget? __) => CustomPaint(
        painter: _NvAccessorySubtreePainter(
          controller: controller,
          painter: painter,
          nodeId: accessory.nodeId,
          devicePixelRatio: dpr,
        ),
        child: const SizedBox.expand(),
      ),
    );
    if (!accessory.interactive) return painted;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTapUp: (TapUpDetails d) => _handleTap(d.localPosition),
      child: painted,
    );
  }
}

final class _NvAccessorySubtreePainter extends CustomPainter {
  const _NvAccessorySubtreePainter({
    required this.controller,
    required this.painter,
    required this.nodeId,
    required this.devicePixelRatio,
  });

  final NvCanvasController controller;
  final NvScenePainter painter;
  final int nodeId;
  final double devicePixelRatio;

  @override
  void paint(Canvas canvas, Size size) {
    if (controller.isDisposed) return;
    controller.withTree((t) {
      painter.paintSubtree(
        canvas,
        t,
        nodeId,
        Offset.zero,
        resources: controller.resources,
        defaultFontFamily: controller.defaultFontFamily,
        devicePixelRatio: devicePixelRatio,
        forceRootOpaque: true,
      );
    });
  }

  @override
  bool shouldRepaint(covariant _NvAccessorySubtreePainter oldDelegate) => true;
}
