/// Live painted + interactive surface hosting one [NvContextMenuAccessory] node subtree,
/// with entrance transitions (`none`, `fade`, `fadeScale`, `slide`) and `transitionDelayMs`.
library;

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:nativeview_context_menu_dart/nativeview_context_menu_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Live painted + interactive surface hosting one [NvContextMenuAccessory] node subtree.
final class NvAccessorySurface extends StatefulWidget {
  const NvAccessorySurface({
    super.key,
    required this.controller,
    required this.painter,
    required this.accessory,
    this.resolvedEdge,
    this.isRtl = false,
  });

  final NvCanvasController controller;
  final NvScenePainter painter;
  final NvContextMenuAccessory accessory;
  final NvAccessoryEdge? resolvedEdge;
  final bool isRtl;

  @override
  State<NvAccessorySurface> createState() => _NvAccessorySurfaceState();
}

final class _NvAccessorySurfaceState extends State<NvAccessorySurface> with SingleTickerProviderStateMixin {
  static const Duration _fadeDuration = Duration(milliseconds: 180);
  static const Duration _motionDuration = Duration(milliseconds: 200);

  late final AnimationController _animController;
  late final Animation<double> _curved;
  late final Animation<double> _scaleAnim;
  late Animation<Offset> _slideAnim;
  Timer? _delayTimer;

  Offset _slideBegin() {
    final edge = widget.resolvedEdge ?? widget.accessory.edge;
    return switch (edge) {
      NvAccessoryEdge.bottom => const Offset(0.0, -0.25),
      NvAccessoryEdge.leading => Offset(widget.isRtl ? -0.25 : 0.25, 0.0),
      NvAccessoryEdge.trailing => Offset(widget.isRtl ? 0.25 : -0.25, 0.0),
      NvAccessoryEdge.top || NvAccessoryEdge.auto => const Offset(0.0, 0.25),
    };
  }

  @override
  void initState() {
    super.initState();
    final tr = widget.accessory.transition;
    _animController = AnimationController(
      vsync: this,
      duration: tr == NvAccessoryTransition.fade ? _fadeDuration : _motionDuration,
    );
    _curved = CurvedAnimation(parent: _animController, curve: Curves.easeOutCubic);
    _scaleAnim = Tween<double>(begin: 0.88, end: 1.0).animate(_curved);
    _slideAnim = Tween<Offset>(begin: _slideBegin(), end: Offset.zero).animate(_curved);

    if (tr == NvAccessoryTransition.none) {
      _animController.value = 1.0;
    } else {
      final delayMs = widget.accessory.transitionDelayMs.clamp(0, nvContextMenuMaxTransitionDelayMs);
      if (delayMs > 0) {
        _delayTimer = Timer(Duration(milliseconds: delayMs), () {
          if (mounted) _animController.forward();
        });
      } else {
        _animController.forward();
      }
    }
  }

  @override
  void didUpdateWidget(covariant NvAccessorySurface oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.resolvedEdge != widget.resolvedEdge ||
        oldWidget.isRtl != widget.isRtl ||
        oldWidget.accessory.edge != widget.accessory.edge) {
      _slideAnim = Tween<Offset>(begin: _slideBegin(), end: Offset.zero).animate(_curved);
    }
  }

  @override
  void dispose() {
    _delayTimer?.cancel();
    _delayTimer = null;
    _animController.dispose();
    super.dispose();
  }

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
    if (!widget.accessory.interactive || widget.controller.isDisposed) return;
    final target = widget.controller.withTree((t) {
      final idx = t.s.indexOf(widget.accessory.nodeId);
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
      widget.controller.dispatch(<RuntimeEvent>[
        RuntimeEvent.press(target, localPosition.dx, localPosition.dy, timestampUs: ts),
      ]);
    }
  }

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
    final painted = ListenableBuilder(
      listenable: widget.controller,
      builder: (BuildContext _, Widget? __) => CustomPaint(
        painter: _NvAccessorySubtreePainter(
          controller: widget.controller,
          painter: widget.painter,
          nodeId: widget.accessory.nodeId,
          devicePixelRatio: dpr,
        ),
        child: const SizedBox.expand(),
      ),
    );
    final interactiveChild = widget.accessory.interactive
        ? GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTapUp: (TapUpDetails d) => _handleTap(d.localPosition),
            child: painted,
          )
        : painted;

    return switch (widget.accessory.transition) {
      NvAccessoryTransition.none => interactiveChild,
      NvAccessoryTransition.fade => FadeTransition(opacity: _curved, child: interactiveChild),
      NvAccessoryTransition.fadeScale => FadeTransition(
          opacity: _curved,
          child: ScaleTransition(scale: _scaleAnim, child: interactiveChild),
        ),
      NvAccessoryTransition.slide => FadeTransition(
          opacity: _curved,
          child: SlideTransition(position: _slideAnim, child: interactiveChild),
        ),
    };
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
