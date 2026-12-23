/// Pure-Dart accessory placement enums and value model for `nv.res.context_menu_spec`.
library;

import 'dart:math' as math;

import 'nv_context_menu_policy.generated.dart';
import 'nv_context_menu_wire_policy.generated.dart';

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
  trailing(NvContextMenuWirePolicy.contextMenuAccessoryEdgeTrailing);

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
  end(NvContextMenuWirePolicy.contextMenuAccessoryAlignmentEnd);

  const NvAccessoryAlignment(this.wire);
  final int wire;

  static NvAccessoryAlignment? fromWire(int wire) {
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
  });

  final int nodeId;
  final NvAccessoryLocation location;
  final NvAccessoryEdge edge;
  final NvAccessoryAlignment alignment;
  final double offsetX;
  final double offsetY;
  final bool interactive;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuAccessory &&
      other.nodeId == nodeId &&
      other.location == location &&
      other.edge == edge &&
      other.alignment == alignment &&
      other.offsetX == offsetX &&
      other.offsetY == offsetY &&
      other.interactive == interactive;

  @override
  int get hashCode =>
      Object.hash(nodeId, location, edge, alignment, offsetX, offsetY, interactive);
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

double _alignHorizontal(double start, double targetW, double itemW, NvAccessoryAlignment align, bool isRtl) {
  return switch (align) {
    NvAccessoryAlignment.start => isRtl ? start + targetW - itemW : start,
    NvAccessoryAlignment.center => start + (targetW - itemW) * 0.5,
    NvAccessoryAlignment.end => isRtl ? start : start + targetW - itemW,
  };
}

double _alignVertical(double start, double targetH, double itemH, NvAccessoryAlignment align) {
  return switch (align) {
    NvAccessoryAlignment.start => start,
    NvAccessoryAlignment.center => start + (targetH - itemH) * 0.5,
    NvAccessoryAlignment.end => start + targetH - itemH,
  };
}

/// Computes positioned and viewport-clamped rects for [accessories] anchored to [previewRect]
/// (falling back to [menuRect] when absent) or [menuRect], stacking siblings on the same
/// `(location, edge)` and mirroring `leading`/`trailing` and horizontal `start`/`end` in RTL.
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
  final margin = (viewportMargin ?? NvContextMenuPolicy.contextMenuViewportMarginPx.toDouble()).clamp(0.0, double.infinity);
  final hasPreview = previewRect != null && !previewRect.isEmpty;
  final hasMenu = !menuRect.isEmpty;
  final edgeStacks = List<double>.filled(8, 0.0);
  final out = <NvAccessoryRect>[];

  for (var i = 0; i < accessories.length; i++) {
    final acc = accessories[i];
    final sz = i < sizes.length ? sizes[i] : (width: 0.0, height: 0.0);
    final w = (sz.width.isFinite && sz.width > 0.0) ? sz.width : nvContextMenuAccessoryFallbackWidth;
    final h = (sz.height.isFinite && sz.height > 0.0) ? sz.height : nvContextMenuAccessoryFallbackHeight;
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

    final slot = effLoc.index * 4 + acc.edge.index;
    final stack = edgeStacks[slot];
    double x;
    double y;
    switch (acc.edge) {
      case NvAccessoryEdge.top:
        x = _alignHorizontal(target.x, target.width, w, acc.alignment, isRtl) + ox;
        y = target.y - h + oy - stack;
        edgeStacks[slot] = stack + h + stackGap;
      case NvAccessoryEdge.bottom:
        x = _alignHorizontal(target.x, target.width, w, acc.alignment, isRtl) + ox;
        y = target.bottom + oy + stack;
        edgeStacks[slot] = stack + h + stackGap;
      case NvAccessoryEdge.leading:
        x = isRtl ? (target.right + ox + stack) : (target.x - w + ox - stack);
        y = _alignVertical(target.y, target.height, h, acc.alignment) + oy;
        edgeStacks[slot] = stack + w + stackGap;
      case NvAccessoryEdge.trailing:
        x = isRtl ? (target.x - w + ox - stack) : (target.right + ox + stack);
        y = _alignVertical(target.y, target.height, h, acc.alignment) + oy;
        edgeStacks[slot] = stack + w + stackGap;
    }

    if (viewport != null && !viewport.isEmpty) {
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
