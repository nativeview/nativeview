/// Pure-Dart accessory placement enums and value model for `nv.res.context_menu_spec`.
library;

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
