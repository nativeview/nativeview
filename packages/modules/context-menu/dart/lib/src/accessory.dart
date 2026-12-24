/// Pure-Dart accessory placement enums, customization enums, and geometry solver for
/// `nv.res.context_menu_spec` (wire v3).
library;

import 'dart:math' as math;

import 'nv_context_menu_policy.generated.dart';
import 'nv_context_menu_wire_policy.generated.dart';

enum NvMenuElementSize {
  defaultSize(NvContextMenuWirePolicy.contextMenuElementSizeDefault),
  small(NvContextMenuWirePolicy.contextMenuElementSizeSmall),
  medium(NvContextMenuWirePolicy.contextMenuElementSizeMedium),
  large(NvContextMenuWirePolicy.contextMenuElementSizeLarge);

  const NvMenuElementSize(this.wire);
  final int wire;

  static NvMenuElementSize? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvMenuIconRenderingMode {
  automatic(NvContextMenuWirePolicy.contextMenuIconRenderingAutomatic),
  monochrome(NvContextMenuWirePolicy.contextMenuIconRenderingMonochrome),
  hierarchical(NvContextMenuWirePolicy.contextMenuIconRenderingHierarchical),
  multicolor(NvContextMenuWirePolicy.contextMenuIconRenderingMulticolor);

  const NvMenuIconRenderingMode(this.wire);
  final int wire;

  static NvMenuIconRenderingMode? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvPreviewSize {
  inherit(NvContextMenuWirePolicy.contextMenuPreviewSizeInherit),
  stretch(NvContextMenuWirePolicy.contextMenuPreviewSizeStretch);

  const NvPreviewSize(this.wire);
  final int wire;

  static NvPreviewSize? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvAccessoryLocation {
  preview(NvContextMenuWirePolicy.contextMenuAccessoryLocationPreview),
  menu(NvContextMenuWirePolicy.contextMenuAccessoryLocationMenu);

  const NvAccessoryLocation(this.wire);
  final int wire;

  static NvAccessoryLocation? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvAccessoryEdge {
  top(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTop),
  bottom(NvContextMenuWirePolicy.contextMenuAccessoryEdgeBottom),
  leading(NvContextMenuWirePolicy.contextMenuAccessoryEdgeLeading),
  trailing(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing),
  auto(NvContextMenuWirePolicy.contextMenuAccessoryEdgeAuto);

  const NvAccessoryEdge(this.wire);
  final int wire;

  static NvAccessoryEdge? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvAccessoryAlignment {
  start(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStart),
  center(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentCenter),
  end(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd),
  stretchTarget(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchTarget),
  stretchScreen(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentStretchScreen);

  const NvAccessoryAlignment(this.wire);
  final int wire;

  static NvAccessoryAlignment? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

enum NvAccessoryTransition {
  fadeScale(NvContextMenuWirePolicy.contextMenuAccessoryTransitionFadeScale),
  none(NvContextMenuWirePolicy.contextMenuAccessoryTransitionNone),
  fade(NvContextMenuWirePolicy.contextMenuAccessoryTransitionFade),
  slide(NvContextMenuWirePolicy.contextMenuAccessoryTransitionSlide);

  const NvAccessoryTransition(this.wire);
  final int wire;

  static NvAccessoryTransition? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

final class NvContextMenuAccessory {
  const NvContextMenuAccessory({
    required this.nodeId,
    this.location = NvAccessoryLocation.preview,
    this.edge = NvAccessoryEdge.top,
    this.alignment = NvAccessoryAlignment.center,
    this.offsetX = 0.0,
    this.offsetY = 0.0,
    this.interactive = true,
    this.transition = NvAccessoryTransition.fadeScale,
    this.transitionDelayMs = 0,
  });

  final int nodeId;
  final NvAccessoryLocation location;
  final NvAccessoryEdge edge;
  final NvAccessoryAlignment alignment;
  final double offsetX;
  final double offsetY;
  final bool interactive;
  final NvAccessoryTransition transition;
  final int transitionDelayMs;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuAccessory &&
      other.nodeId == nodeId &&
      other.location == location &&
      other.edge == edge &&
      other.alignment == alignment &&
      other.offsetX == offsetX &&
      other.offsetY == offsetY &&
      other.interactive == interactive &&
      other.transition == transition &&
      other.transitionDelayMs == transitionDelayMs;

  @override
  int get hashCode => Object.hash(
        nodeId,
        location,
        edge,
        alignment,
        offsetX,
        offsetY,
        interactive,
        transition,
        transitionDelayMs,
      );
}

/// Default logical gap between sibling accessories sharing the same `(location, edge)`.
const double nvContextMenuAccessoryStackGap = 8.0;

/// Fallback accessory dimensions when layout has not reported positive bounds yet.
const double nvContextMenuAccessoryFallbackWidth = 120.0;
const double nvContextMenuAccessoryFallbackHeight = 36.0;

/// Pure-Dart axis-aligned logical rectangle for accessory geometry calculations.
final class NvAccessoryRect {
  const NvAccessoryRect(this.x, this.y, this.width, this.height);

  final double x;
  final double y;
  final double width;
  final double height;

  double get right => x + width;
  double get bottom => y + height;
  bool get isEmpty => width <= 0.0 || height <= 0.0;

  @override
  bool operator ==(Object other) =>
      other is NvAccessoryRect &&
      other.x == x &&
      other.y == y &&
      other.width == width &&
      other.height == height;

  @override
  int get hashCode => Object.hash(x, y, width, height);

  @override
  String toString() => 'NvAccessoryRect($x, $y, $width, $height)';
}

NvAccessoryEdge _resolveAutoEdge(
  NvAccessoryEdge edge,
  NvAccessoryRect target,
  NvAccessoryRect? viewport,
  double margin,
) {
  if (edge != NvAccessoryEdge.auto) return edge;
  if (viewport != null && !viewport.isEmpty) {
    final spaceAbove = target.y - (viewport.y + margin);
    final spaceBelow = (viewport.bottom - margin) - target.bottom;
    return spaceBelow > spaceAbove ? NvAccessoryEdge.bottom : NvAccessoryEdge.top;
  }
  return NvAccessoryEdge.top;
}

/// Resolves [NvAccessoryEdge.auto] into [NvAccessoryEdge.top] or [NvAccessoryEdge.bottom].
NvAccessoryEdge nvResolveAccessoryEdge(
  NvAccessoryEdge edge,
  NvAccessoryRect target,
  NvAccessoryRect? viewport, {
  double? viewportMargin,
}) {
  final margin = (viewportMargin ?? NvContextMenuPolicy.contextMenuViewportMarginPx.toDouble())
      .clamp(0.0, double.infinity);
  return _resolveAutoEdge(edge, target, viewport, margin);
}

(double, double) _alignCrossAxis(
  double targetStart,
  double targetLen,
  double itemLen,
  double offset,
  NvAccessoryAlignment align,
  bool flip,
  bool hasVp,
  double vpStart,
  double vpLen,
  double margin,
) {
  if (align == NvAccessoryAlignment.stretchTarget) {
    final len = targetLen > 0.0 ? targetLen : itemLen;
    return (targetStart + offset, len);
  }
  if (align == NvAccessoryAlignment.stretchScreen) {
    if (hasVp) {
      final avail = math.max(0.0, vpLen - 2.0 * margin);
      final len = avail > 0.0 ? avail : itemLen;
      return (vpStart + margin + offset, len);
    }
    final len = targetLen > 0.0 ? targetLen : itemLen;
    return (targetStart + offset, len);
  }
  var eff = align;
  if (flip) {
    if (align == NvAccessoryAlignment.start) {
      eff = NvAccessoryAlignment.end;
    } else if (align == NvAccessoryAlignment.end) {
      eff = NvAccessoryAlignment.start;
    }
  }
  final pos = switch (eff) {
    NvAccessoryAlignment.start => targetStart,
    NvAccessoryAlignment.end => targetStart + targetLen - itemLen,
    _ => targetStart + (targetLen - itemLen) * 0.5,
  };
  return (pos + offset, itemLen);
}

/// Computes positioned and viewport-clamped rects for [accessories] anchored to [previewRect]
/// (falling back to [menuRect] when absent) or [menuRect], resolving `auto` edges and
/// `stretchTarget`/`stretchScreen` alignments, stacking siblings on the same `(location, edge)`,
/// and mirroring `leading`/`trailing` and horizontal `start`/`end` in RTL.
List<NvAccessoryRect> nvComputeAccessoryRects(
  List<NvContextMenuAccessory> accessories,
  List<({double width, double height})> sizes, {
  NvAccessoryRect? previewRect,
  required NvAccessoryRect menuRect,
  NvAccessoryRect? viewport,
  double? viewportMargin,
  bool isRtl = false,
  double stackGap = nvContextMenuAccessoryStackGap,
}) {
  final margin = (viewportMargin ?? NvContextMenuPolicy.contextMenuViewportMarginPx.toDouble())
      .clamp(0.0, double.infinity);
  final hasPreview = previewRect != null && !previewRect.isEmpty;
  final hasMenu = !menuRect.isEmpty;
  final hasVp = viewport != null && !viewport.isEmpty;
  final edgeStacks = List<double>.filled(8, 0.0);
  final out = <NvAccessoryRect>[];

  for (var i = 0; i < accessories.length; i++) {
    final acc = accessories[i];
    final sz = i < sizes.length ? sizes[i] : (width: 0.0, height: 0.0);
    final baseW = (sz.width.isFinite && sz.width > 0.0) ? sz.width : nvContextMenuAccessoryFallbackWidth;
    final baseH = (sz.height.isFinite && sz.height > 0.0) ? sz.height : nvContextMenuAccessoryFallbackHeight;
    final ox = acc.offsetX.isFinite ? acc.offsetX : 0.0;
    final oy = acc.offsetY.isFinite ? acc.offsetY : 0.0;

    final NvAccessoryLocation effLoc;
    final NvAccessoryRect target;
    if (acc.location == NvAccessoryLocation.preview && hasPreview) {
      effLoc = NvAccessoryLocation.preview;
      target = previewRect;
    } else if (hasMenu) {
      effLoc = NvAccessoryLocation.menu;
      target = menuRect;
    } else if (hasPreview) {
      effLoc = NvAccessoryLocation.preview;
      target = previewRect;
    } else {
      effLoc = NvAccessoryLocation.menu;
      target = menuRect;
    }

    final resolvedEdge = _resolveAutoEdge(acc.edge, target, viewport, margin);
    final slot = effLoc.index * 4 + resolvedEdge.index;
    final stack = edgeStacks[slot];
    double x;
    double y;
    var w = baseW;
    var h = baseH;
    switch (resolvedEdge) {
      case NvAccessoryEdge.top:
      case NvAccessoryEdge.auto:
        final (cx, cw) = _alignCrossAxis(
          target.x, target.width, baseW, ox, acc.alignment, isRtl, hasVp,
          hasVp ? viewport.x : 0.0, hasVp ? viewport.width : 0.0, margin,
        );
        x = cx;
        w = cw;
        y = target.y - h + oy - stack;
        edgeStacks[slot] = stack + h + stackGap;
      case NvAccessoryEdge.bottom:
        final (cx, cw) = _alignCrossAxis(
          target.x, target.width, baseW, ox, acc.alignment, isRtl, hasVp,
          hasVp ? viewport.x : 0.0, hasVp ? viewport.width : 0.0, margin,
        );
        x = cx;
        w = cw;
        y = target.bottom + oy + stack;
        edgeStacks[slot] = stack + h + stackGap;
      case NvAccessoryEdge.leading:
        final (cy, ch) = _alignCrossAxis(
          target.y, target.height, baseH, oy, acc.alignment, false, hasVp,
          hasVp ? viewport.y : 0.0, hasVp ? viewport.height : 0.0, margin,
        );
        x = isRtl ? (target.right - ox + stack) : (target.x - w + ox - stack);
        y = cy;
        h = ch;
        edgeStacks[slot] = stack + w + stackGap;
      case NvAccessoryEdge.trailing:
        final (cy, ch) = _alignCrossAxis(
          target.y, target.height, baseH, oy, acc.alignment, false, hasVp,
          hasVp ? viewport.y : 0.0, hasVp ? viewport.height : 0.0, margin,
        );
        x = isRtl ? (target.x - w - ox - stack) : (target.right + ox + stack);
        y = cy;
        h = ch;
        edgeStacks[slot] = stack + w + stackGap;
    }

    if (hasVp) {
      final minX = viewport.x + margin;
      final maxX = math.max(minX, viewport.right - margin - w);
      final minY = viewport.y + margin;
      final maxY = math.max(minY, viewport.bottom - margin - h);
      x = x.clamp(minX, maxX);
      y = y.clamp(minY, maxY);
    }
    out.add(NvAccessoryRect(x, y, w, h));
  }
  return out;
}
