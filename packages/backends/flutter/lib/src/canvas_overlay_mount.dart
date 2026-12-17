part of 'canvas_view.dart';

/// Mounts one captured [NvTableOverlay] widget over its node: aligned to the node's live rect,
/// transform and clip, with press light-dismiss and press focus routed through the canvas.
extension on _NvCanvasViewState {
  Offset _surfacePoint(Offset globalPosition, Offset fallback) {
    final ro = _surfaceKey.currentContext?.findRenderObject();
    return ro is RenderBox && ro.hasSize ? ro.globalToLocal(globalPosition) : fallback;
  }

  Widget _buildPositionedOverlay(BuildContext context, NvCanvasController c, int epoch, NvCapturedOverlay entry) {
    final snap = entry.snapshot;
    final key = ValueKey<(Key64, int, int)>((entry.overlay.tableKey, epoch, snap.nodeId));
    var built = entry.overlay.buildErased(context, c, snap);
    final syncFocusOnPress = !entry.overlay.ownsKeyboardFocus;
    built = Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: (e) {
        final primary = (e.buttons & kSecondaryButton) == 0 && (e.buttons & kMiddleMouseButton) == 0;
        if (!primary) return;
        final surfacePt = _surfacePoint(e.position, snap.rect.topLeft + e.localPosition);
        final hit = c.pressHit(surfacePt) ?? 0;
        if (!c.isHitWithinOverlay(hit, snap.nodeId)) return;
        final ro = _surfaceKey.currentContext?.findRenderObject();
        if (ro is RenderNvCanvas) ro.noteOverlayLightDismiss(e.pointer, e.timeStamp);
        c.lightDismissOnOverlayPress(surfacePt, timestampUs: e.timeStamp.inMicroseconds, knownHit: hit);
        if (syncFocusOnPress && c.focusOverlayOnPress(surfacePt, knownHit: hit) && !_isFocusOwningOverlay(c.focusedNodeId)) {
          _focus.requestFocus();
        }
      },
      child: built,
    );
    if (entry.occluders.isNotEmpty && snap.transform == null) {
      built = ClipPath(clipper: _OccludedClipper(snap.rect, entry.occluders), child: built);
    }
    if (snap.transform case final m?) {
      final rx = snap.rect.left, ry = snap.rect.top;
      final localM = (a: m.a, b: m.b, c: m.c, d: m.d, tx: m.a * rx + m.c * ry + m.tx - rx, ty: m.b * rx + m.d * ry + m.ty - ry);
      built = Transform(transform: Matrix4.fromFloat64List(nvMatrix4FromAffine(localM)), child: built);
    }
    final clip = snap.clipRect;
    if (clip == null) return Positioned.fromRect(key: key, rect: snap.rect, child: built);
    return Positioned.fromRect(
      key: key,
      rect: clip,
      child: ClipRect(
        child: Stack(
          fit: StackFit.expand,
          clipBehavior: Clip.hardEdge,
          children: <Widget>[Positioned.fromRect(rect: snap.rect.shift(-clip.topLeft), child: built)],
        ),
      ),
    );
  }
}

/// Clips a mounted overlay widget (laid out at surface rect [rect]) out of the [occluders] the
/// canvas paints above it; hit testing follows the clip, so presses there reach the canvas.
final class _OccludedClipper extends CustomClipper<Path> {
  _OccludedClipper(this.rect, this.occluders);

  final Rect rect;
  final List<Rect> occluders;

  @override
  Path getClip(Size size) {
    final cut = Path();
    for (final o in occluders) {
      cut.addRect(o.shift(-rect.topLeft));
    }
    return Path.combine(PathOperation.difference, Path()..addRect(Offset.zero & size), cut);
  }

  @override
  bool shouldReclip(_OccludedClipper old) => old.rect != rect || !listEquals(old.occluders, occluders);
}
