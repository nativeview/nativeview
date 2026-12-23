/// Pure-Dart value models for `nv.res.context_menu_spec` and `nv.res.context_menu_deferred`
/// (wire v3).
library;

import 'accessory.dart';
import 'nv_context_menu_wire_policy.generated.dart';

export 'accessory.dart';
export 'codec.dart';

const int nvContextMenuWireVersion = NvContextMenuWirePolicy.contextMenuWireVersion;
const int nvContextMenuMaxItems = NvContextMenuWirePolicy.contextMenuMaxItems;
const int nvContextMenuMaxDepth = NvContextMenuWirePolicy.contextMenuMaxDepth;
const int nvContextMenuMaxStrBytes = NvContextMenuWirePolicy.contextMenuMaxStrBytes;
const int nvContextMenuMaxDeferredEntries = NvContextMenuWirePolicy.contextMenuMaxDeferredEntries;
const int nvContextMenuMaxAccessories = NvContextMenuWirePolicy.contextMenuMaxAccessories;
const int nvContextMenuMaxTransitionDelayMs = NvContextMenuWirePolicy.contextMenuMaxTransitionDelayMs;
const int nvContextMenuAccessoryWords = NvContextMenuWirePolicy.contextMenuAccessoryWords;
const int nvContextMenuSpecHeaderWords = NvContextMenuWirePolicy.contextMenuSpecHeaderWords;

const int nvSpecFlagHasPreview = NvContextMenuWirePolicy.contextMenuSpecFlagHasPreview;
const int nvSpecFlagHasAccessories = NvContextMenuWirePolicy.contextMenuSpecFlagHasAccessories;
const int nvSpecFlagHasPreviewBgColor = NvContextMenuWirePolicy.contextMenuSpecFlagHasPreviewBgColor;

const int nvMenuElementAction = NvContextMenuWirePolicy.contextMenuElementAction;
const int nvMenuElementSubmenu = NvContextMenuWirePolicy.contextMenuElementSubmenu;
const int nvMenuElementSeparator = NvContextMenuWirePolicy.contextMenuElementSeparator;
const int nvMenuElementDeferred = NvContextMenuWirePolicy.contextMenuElementDeferred;

const int nvActionAttrDestructive = 1 << 0;
const int nvActionAttrDisabled = 1 << 1;
const int nvActionAttrHidden = 1 << 2;
const int nvActionAttrKeepsPresented = 1 << 3;
const int nvActionAttrAll = 0xF;

const int nvSubmenuOptDisplayInline = 1 << 0;
const int nvSubmenuOptDestructive = 1 << 1;
const int nvSubmenuOptSingleSelection = 1 << 2;
const int nvSubmenuOptAll = 0x7;

/// Tri-state checkmark state, mapped to its `CONTEXT_MENU_ITEM_STATE_*` wire word.
enum NvMenuItemState {
  off(NvContextMenuWirePolicy.contextMenuItemStateOff),
  on(NvContextMenuWirePolicy.contextMenuItemStateOn),
  mixed(NvContextMenuWirePolicy.contextMenuItemStateMixed);

  const NvMenuItemState(this.wire);
  final int wire;

  static NvMenuItemState? fromWire(int wire) {
    for (final s in values) {
      if (s.wire == wire) return s;
    }
    return null;
  }
}

enum NvPreviewCommitStyle {
  dismiss(NvContextMenuWirePolicy.contextMenuPreviewCommitDismiss),
  pop(NvContextMenuWirePolicy.contextMenuPreviewCommitPop);

  const NvPreviewCommitStyle(this.wire);
  final int wire;

  static NvPreviewCommitStyle? fromWire(int wire) {
    for (final v in values) {
      if (v.wire == wire) return v;
    }
    return null;
  }
}

final class NvContextMenuPreviewConfig {
  const NvContextMenuPreviewConfig({
    this.customNodeId = 0,
    this.targetNodeId = 0,
    this.width = 0.0,
    this.height = 0.0,
    this.borderRadius = -1.0,
    this.backgroundColor,
    this.commitStyle = NvPreviewCommitStyle.dismiss,
    this.sizeMode = NvPreviewSize.inherit,
  });

  final int customNodeId;
  final int targetNodeId;
  final double width;
  final double height;
  final double borderRadius;
  final int? backgroundColor;
  final NvPreviewCommitStyle commitStyle;
  final NvPreviewSize sizeMode;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuPreviewConfig &&
      other.customNodeId == customNodeId &&
      other.targetNodeId == targetNodeId &&
      other.width == width &&
      other.height == height &&
      other.borderRadius == borderRadius &&
      other.backgroundColor == backgroundColor &&
      other.commitStyle == commitStyle &&
      other.sizeMode == sizeMode;

  @override
  int get hashCode => Object.hash(
        customNodeId,
        targetNodeId,
        width,
        height,
        borderRadius,
        backgroundColor,
        commitStyle,
        sizeMode,
      );
}

final class NvContextMenuItem {
  const NvContextMenuItem({
    required this.kind,
    this.id = 0,
    this.flags = 0,
    this.state = NvMenuItemState.off,
    this.preferredElementSize = NvMenuElementSize.defaultSize,
    this.iconColor,
    this.iconRendering = NvMenuIconRenderingMode.automatic,
    this.title = '',
    this.subtitle = '',
    this.icon = '',
    this.children = const <NvContextMenuItem>[],
  });

  const NvContextMenuItem.action({
    required int id,
    required String title,
    String subtitle = '',
    String icon = '',
    int? iconColor,
    NvMenuIconRenderingMode iconRendering = NvMenuIconRenderingMode.automatic,
    int attributes = 0,
    NvMenuItemState state = NvMenuItemState.off,
  }) : this(
          kind: nvMenuElementAction,
          id: id,
          flags: attributes,
          state: state,
          iconColor: iconColor,
          iconRendering: iconRendering,
          title: title,
          subtitle: subtitle,
          icon: icon,
        );

  const NvContextMenuItem.submenu({
    required int id,
    required String title,
    String subtitle = '',
    String icon = '',
    int? iconColor,
    NvMenuIconRenderingMode iconRendering = NvMenuIconRenderingMode.automatic,
    int options = 0,
    NvMenuElementSize preferredElementSize = NvMenuElementSize.defaultSize,
    List<NvContextMenuItem> children = const <NvContextMenuItem>[],
  }) : this(
          kind: nvMenuElementSubmenu,
          id: id,
          flags: options,
          preferredElementSize: preferredElementSize,
          iconColor: iconColor,
          iconRendering: iconRendering,
          title: title,
          subtitle: subtitle,
          icon: icon,
          children: children,
        );

  const NvContextMenuItem.separator() : this(kind: nvMenuElementSeparator);

  const NvContextMenuItem.deferred({required int deferredId})
      : this(kind: nvMenuElementDeferred, id: deferredId);

  final int kind;
  final int id;
  final int flags;
  final NvMenuItemState state;
  final NvMenuElementSize preferredElementSize;
  final int? iconColor;
  final NvMenuIconRenderingMode iconRendering;
  final String title;
  final String subtitle;
  final String icon;
  final List<NvContextMenuItem> children;

  bool get isDestructive => kind == nvMenuElementAction
      ? (flags & nvActionAttrDestructive) != 0
      : (flags & nvSubmenuOptDestructive) != 0;
  bool get isDisabled => kind == nvMenuElementAction && (flags & nvActionAttrDisabled) != 0;
  bool get isHidden => kind == nvMenuElementAction && (flags & nvActionAttrHidden) != 0;
  bool get keepsMenuPresented =>
      kind == nvMenuElementAction && (flags & nvActionAttrKeepsPresented) != 0;
  bool get isDisplayInline =>
      kind == nvMenuElementSubmenu && (flags & nvSubmenuOptDisplayInline) != 0;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuItem &&
      other.kind == kind &&
      other.id == id &&
      other.flags == flags &&
      other.state == state &&
      other.preferredElementSize == preferredElementSize &&
      other.iconColor == iconColor &&
      other.iconRendering == iconRendering &&
      other.title == title &&
      other.subtitle == subtitle &&
      other.icon == icon &&
      _listEquals(other.children, children);

  @override
  int get hashCode => Object.hash(
        kind,
        id,
        flags,
        state,
        preferredElementSize,
        iconColor,
        iconRendering,
        title,
        subtitle,
        icon,
        Object.hashAll(children),
      );
}

final class NvContextMenuSpec {
  const NvContextMenuSpec({
    this.title = '',
    this.items = const <NvContextMenuItem>[],
    this.preview,
    this.accessories = const <NvContextMenuAccessory>[],
    this.preferredElementSize = NvMenuElementSize.defaultSize,
  });

  static const NvContextMenuSpec empty = NvContextMenuSpec();

  final String title;
  final List<NvContextMenuItem> items;
  final NvContextMenuPreviewConfig? preview;
  final List<NvContextMenuAccessory> accessories;
  final NvMenuElementSize preferredElementSize;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuSpec &&
      other.title == title &&
      other.preferredElementSize == preferredElementSize &&
      other.preview == preview &&
      _listEquals(other.accessories, accessories) &&
      _listEquals(other.items, items);

  @override
  int get hashCode => Object.hash(
        title,
        preferredElementSize,
        Object.hashAll(items),
        preview,
        Object.hashAll(accessories),
      );
}

final class NvContextMenuDeferred {
  const NvContextMenuDeferred({
    this.revision = 0,
    this.entries = const <int, List<NvContextMenuItem>>{},
  });

  static const NvContextMenuDeferred empty = NvContextMenuDeferred();

  final int revision;
  final Map<int, List<NvContextMenuItem>> entries;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuDeferred &&
      other.revision == revision &&
      _deferredMapEquals(other.entries, entries);

  @override
  int get hashCode {
    final sortedKeys = entries.keys.toList()..sort();
    return Object.hash(
      revision,
      Object.hashAll(sortedKeys.map((k) => Object.hash(k, Object.hashAll(entries[k]!)))),
    );
  }
}

bool _listEquals<T>(List<T> a, List<T> b) {
  if (identical(a, b)) return true;
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

bool _deferredMapEquals(Map<int, List<NvContextMenuItem>> a, Map<int, List<NvContextMenuItem>> b) {
  if (identical(a, b)) return true;
  if (a.length != b.length) return false;
  for (final entry in a.entries) {
    final otherList = b[entry.key];
    if (otherList == null || !_listEquals(entry.value, otherList)) return false;
  }
  return true;
}
