/// Flutter [ScrollPhysics] implementing NativeView item-level scroll snapping on top of native
/// platform physics ([BouncingScrollPhysics] on Apple, [ClampingScrollPhysics] on Android/desktop).
library;

import 'package:flutter/physics.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Custom [ScrollPhysics] whose [createBallisticSimulation] projects the natural platform ballistic
/// resting offset via its parent physics and delegates snap target resolution to the shared
/// [nvResolveItemSnapAxis] solver.
class NvSnapScrollPhysics extends ScrollPhysics {
  const NvSnapScrollPhysics({
    required this.items,
    this.strictness = NvScrollSnapStrictness.mandatory,
    this.padStart = 0.0,
    this.padEnd = 0.0,
    this.isRtl = false,
    super.parent,
  });

  final List<NvItemSnapSpan> items;
  final int strictness;
  final double padStart;
  final double padEnd;
  final bool isRtl;

  @override
  NvSnapScrollPhysics applyTo(ScrollPhysics? ancestor) => NvSnapScrollPhysics(
        items: items,
        strictness: strictness,
        padStart: padStart,
        padEnd: padEnd,
        isRtl: isRtl,
        parent: buildParent(ancestor),
      );

  double _projectRestingOffset(ScrollMetrics position, double velocity) {
    final base = super.createBallisticSimulation(position, velocity);
    if (base == null) return position.pixels;
    final end = base.x(double.infinity);
    if (end.isFinite) return end;
    // Fallback for simulations without a closed-form limit at infinity: sample forward to rest.
    var t = 0.0;
    while (t < 8.0 && !base.isDone(t)) {
      t += 0.05;
    }
    final x = base.x(t);
    return x.isFinite ? x : position.pixels;
  }

  @override
  Simulation? createBallisticSimulation(ScrollMetrics position, double velocity) {
    // Preserve native overscroll bounce / clamp recovery when already out of range.
    if ((velocity <= 0.0 && position.pixels <= position.minScrollExtent) ||
        (velocity >= 0.0 && position.pixels >= position.maxScrollExtent)) {
      return super.createBallisticSimulation(position, velocity);
    }
    if (items.isEmpty || !(position.viewportDimension > 0.0)) {
      return super.createBallisticSimulation(position, velocity);
    }
    final projected = _projectRestingOffset(position, velocity);
    final res = nvResolveItemSnapAxis(
      NvItemSnapAxisParams(
        currentOffset: position.pixels,
        projectedOffset: projected,
        velocity: velocity,
        viewport: position.viewportDimension,
        minOffset: position.minScrollExtent,
        maxOffset: position.maxScrollExtent,
        padStart: padStart,
        padEnd: padEnd,
        strictness: strictness,
        isRtl: isRtl,
      ),
      (emit) {
        for (final item in items) {
          emit(item);
        }
      },
    );
    if (res == null) {
      return super.createBallisticSimulation(position, velocity);
    }
    final tol = toleranceFor(position);
    if ((res.offset - position.pixels).abs() <= tol.distance && velocity.abs() <= tol.velocity) {
      return null;
    }
    return ScrollSpringSimulation(spring, position.pixels, res.offset, velocity, tolerance: tol);
  }

  @override
  bool get allowImplicitScrolling => false;
}
