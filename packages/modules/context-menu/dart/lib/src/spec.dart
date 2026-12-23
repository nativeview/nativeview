/// Pure-Dart flat-word codecs and value models for `nv.res.context_menu_spec` and
/// `nv.res.context_menu_deferred`.
library;

import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'accessory.dart';
import 'nv_context_menu_tables.generated.dart';
import 'nv_context_menu_wire_policy.generated.dart';

export 'accessory.dart';

const int nvContextMenuWireVersion = NvContextMenuWirePolicy.contextMenuWireVersion;
const int nvContextMenuMaxItems = NvContextMenuWirePolicy.contextMenuMaxItems;
const int nvContextMenuMaxDepth = NvContextMenuWirePolicy.contextMenuMaxDepth;
const int nvContextMenuMaxStrBytes = NvContextMenuWirePolicy.contextMenuMaxStrBytes;
const int nvContextMenuMaxDeferredEntries = NvContextMenuWirePolicy.contextMenuMaxDeferredEntries;
const int nvContextMenuMaxAccessories = NvContextMenuWirePolicy.contextMenuMaxAccessories;
const int nvContextMenuAccessoryWords = NvContextMenuWirePolicy.contextMenuAccessoryWords;
const int nvContextMenuSpecHeaderWords = NvContextMenuWirePolicy.contextMenuSpecHeaderWords;

const int nvSpecFlagHasPreview = NvContextMenuWirePolicy.contextMenuSpecFlagHasPreview;
const int nvSpecFlagHasAccessories = NvContextMenuWirePolicy.contextMenuSpecFlagHasAccessories;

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

  /// The encoded state word.
  final int wire;

  /// Decodes a state word, or `null` when out of range.
  static NvMenuItemState? fromWire(int wire) {
    for (final s in values) {
      if (s.wire == wire) return s;
    }
    return null;
  }
}

enum NvPreviewCommitStyle { dismiss, pop }

final class NvContextMenuPreviewConfig {
  const NvContextMenuPreviewConfig({
    this.customNodeId = 0,
    this.width = 0.0,
    this.height = 0.0,
    this.borderRadius = -1.0,
    this.commitStyle = NvPreviewCommitStyle.dismiss,
  });

  final int customNodeId;
  final double width;
  final double height;
  final double borderRadius;
  final NvPreviewCommitStyle commitStyle;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuPreviewConfig &&
      other.customNodeId == customNodeId &&
      other.width == width &&
      other.height == height &&
      other.borderRadius == borderRadius &&
      other.commitStyle == commitStyle;

  @override
  int get hashCode => Object.hash(customNodeId, width, height, borderRadius, commitStyle);
}

final class NvContextMenuItem {
  const NvContextMenuItem({
    required this.kind,
    this.id = 0,
    this.flags = 0,
    this.state = NvMenuItemState.off,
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
    int attributes = 0,
    NvMenuItemState state = NvMenuItemState.off,
  }) : this(
          kind: nvMenuElementAction,
          id: id,
          flags: attributes,
          state: state,
          title: title,
          subtitle: subtitle,
          icon: icon,
        );

  const NvContextMenuItem.submenu({
    required int id,
    required String title,
    String subtitle = '',
    String icon = '',
    int options = 0,
    List<NvContextMenuItem> children = const <NvContextMenuItem>[],
  }) : this(
          kind: nvMenuElementSubmenu,
          id: id,
          flags: options,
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
  });

  static const NvContextMenuSpec empty = NvContextMenuSpec();

  final String title;
  final List<NvContextMenuItem> items;
  final NvContextMenuPreviewConfig? preview;
  final List<NvContextMenuAccessory> accessories;

  @override
  bool operator ==(Object other) =>
      other is NvContextMenuSpec &&
      other.title == title &&
      other.preview == preview &&
      _listEquals(other.accessories, accessories) &&
      _listEquals(other.items, items);

  @override
  int get hashCode =>
      Object.hash(title, Object.hashAll(items), preview, Object.hashAll(accessories));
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

abstract final class NvContextMenuCodec {
  static const Key64 specResourceKind = ContextMenuTable.specResourceKind;
  static const Key64 deferredResourceKind = ContextMenuTable.deferredResolutionResourceKind;
  static final Float32List _f32Scratch = Float32List(1);

  static bool _isFiniteF32(double v) {
    if (!v.isFinite) return false;
    _f32Scratch[0] = v;
    return _f32Scratch[0].isFinite;
  }

  static NvContextMenuSpec? decodeSpec(Uint8List bytes) {
    if (bytes.length < (nvContextMenuSpecHeaderWords + 2) * 4 || (bytes.length % 4) != 0) {
      return null;
    }
    final bd = ByteData.sublistView(bytes);
    final totalWords = bytes.length ~/ 4;
    if (bd.getUint32(0, Endian.little) != nvContextMenuWireVersion) return null;
    final flags = bd.getUint32(4, Endian.little);
    if ((flags & ~(nvSpecFlagHasPreview | nvSpecFlagHasAccessories)) != 0) return null;
    final accCount = bd.getUint32(8, Endian.little);
    final hasAcc = (flags & nvSpecFlagHasAccessories) != 0;
    if (accCount > nvContextMenuMaxAccessories ||
        (!hasAcc && accCount != 0) ||
        (hasAcc && accCount == 0)) {
      return null;
    }

    final pvNode = bd.getUint32(12, Endian.little);
    final pvW = bd.getFloat32(16, Endian.little);
    final pvH = bd.getFloat32(20, Endian.little);
    final pvR = bd.getFloat32(24, Endian.little);
    final commit = bd.getUint32(28, Endian.little);
    if (!pvW.isFinite || pvW < 0 || !pvH.isFinite || pvH < 0 || !pvR.isFinite || commit > 1) {
      return null;
    }

    final pv = (flags & nvSpecFlagHasPreview) != 0
        ? NvContextMenuPreviewConfig(
            customNodeId: pvNode,
            width: pvW,
            height: pvH,
            borderRadius: pvR,
            commitStyle: commit == 1 ? NvPreviewCommitStyle.pop : NvPreviewCommitStyle.dismiss,
          )
        : null;

    final pos = <int>[nvContextMenuSpecHeaderWords];
    final accWords = accCount * nvContextMenuAccessoryWords;
    if (pos[0] + accWords + 2 > totalWords) return null;
    final accessories = <NvContextMenuAccessory>[];
    for (var i = 0; i < accCount; i++) {
      final nodeId = bd.getUint32(pos[0] * 4, Endian.little);
      final packed = bd.getUint32((pos[0] + 1) * 4, Endian.little);
      final ox = bd.getFloat32((pos[0] + 2) * 4, Endian.little);
      final oy = bd.getFloat32((pos[0] + 3) * 4, Endian.little);
      pos[0] += nvContextMenuAccessoryWords;
      final loc = NvAccessoryLocation.fromWire(packed & 0xFF);
      final edge = NvAccessoryEdge.fromWire((packed >> 8) & 0xFF);
      final align = NvAccessoryAlignment.fromWire((packed >> 16) & 0xFF);
      final interactiveRaw = (packed >> 24) & 0xFF;
      if (nodeId == 0 ||
          loc == null ||
          edge == null ||
          align == null ||
          interactiveRaw > 1 ||
          !ox.isFinite ||
          !oy.isFinite) {
        return null;
      }
      accessories.add(NvContextMenuAccessory(
        nodeId: nodeId,
        location: loc,
        edge: edge,
        alignment: align,
        offsetX: ox,
        offsetY: oy,
        interactive: interactiveRaw != 0,
      ));
    }

    final title = _readStr(bytes, bd, totalWords, pos);
    if (title == null || pos[0] >= totalWords) return null;
    final count = bd.getUint32(pos[0] * 4, Endian.little);
    pos[0]++;
    final total = <int>[0];
    final items = _decodeItems(bytes, bd, totalWords, pos, count, 0, total, allowDeferred: true);
    if (items == null || pos[0] != totalWords) return null;

    return NvContextMenuSpec(
      title: title,
      items: List<NvContextMenuItem>.unmodifiable(items),
      preview: pv,
      accessories: List<NvContextMenuAccessory>.unmodifiable(accessories),
    );
  }

  static NvContextMenuDeferred? decodeDeferred(Uint8List bytes) {
    if (bytes.length < 12 || (bytes.length % 4) != 0) return null;
    final bd = ByteData.sublistView(bytes);
    final totalWords = bytes.length ~/ 4;
    if (bd.getUint32(0, Endian.little) != nvContextMenuWireVersion) return null;
    final revision = bd.getUint32(4, Endian.little);
    final entryCount = bd.getUint32(8, Endian.little);
    if (entryCount > nvContextMenuMaxDeferredEntries) return null;
    final pos = <int>[3];
    final total = <int>[0];
    final map = <int, List<NvContextMenuItem>>{};
    for (var i = 0; i < entryCount; i++) {
      if (pos[0] + 2 > totalWords) return null;
      final defId = bd.getUint32(pos[0] * 4, Endian.little);
      final count = bd.getUint32((pos[0] + 1) * 4, Endian.little);
      pos[0] += 2;
      final items = _decodeItems(bytes, bd, totalWords, pos, count, 0, total, allowDeferred: false);
      if (items == null) return null;
      map.putIfAbsent(defId, () => List<NvContextMenuItem>.unmodifiable(items));
    }
    if (pos[0] != totalWords) return null;
    return NvContextMenuDeferred(
      revision: revision,
      entries: Map<int, List<NvContextMenuItem>>.unmodifiable(map),
    );
  }

  static Uint8List? encodeSpec(NvContextMenuSpec spec) {
    final out = BytesBuilder(copy: false);
    final tmp = ByteData(4);
    void pushU32(int v) {
      tmp.setUint32(0, v, Endian.little);
      out.add(tmp.buffer.asUint8List().sublist(0, 4));
    }

    void pushF32(double v) {
      tmp.setFloat32(0, v, Endian.little);
      out.add(tmp.buffer.asUint8List().sublist(0, 4));
    }

    bool pushStr(String s) {
      final enc = utf8.encode(s);
      if (enc.length > nvContextMenuMaxStrBytes) return false;
      pushU32(enc.length);
      out.add(enc);
      final rem = enc.length % 4;
      if (rem != 0) {
        out.add(Uint8List(4 - rem));
      }
      return true;
    }

    bool encodeItems(List<NvContextMenuItem> items, int depth, List<int> total) {
      if (depth > nvContextMenuMaxDepth) return false;
      for (final it in items) {
        if (++total[0] > nvContextMenuMaxItems) return false;
        pushU32(it.kind);
        if (it.kind == nvMenuElementAction) {
          if ((it.flags & ~nvActionAttrAll) != 0) return false;
          pushU32(it.id);
          pushU32(it.flags);
          pushU32(it.state.wire);
          if (!pushStr(it.title) || !pushStr(it.subtitle) || !pushStr(it.icon)) return false;
        } else if (it.kind == nvMenuElementSubmenu) {
          if ((it.flags & ~nvSubmenuOptAll) != 0 || depth + 1 > nvContextMenuMaxDepth) return false;
          pushU32(it.id);
          pushU32(it.flags);
          pushU32(it.children.length);
          if (!pushStr(it.title) || !pushStr(it.subtitle) || !pushStr(it.icon)) return false;
          if (!encodeItems(it.children, depth + 1, total)) return false;
        } else if (it.kind == nvMenuElementSeparator) {
          // No payload words.
        } else if (it.kind == nvMenuElementDeferred) {
          pushU32(it.id);
        } else {
          return false;
        }
      }
      return true;
    }

    var flags = 0;
    final pv = spec.preview ?? const NvContextMenuPreviewConfig();
    if (spec.preview != null) {
      if (!_isFiniteF32(pv.width) ||
          pv.width < 0 ||
          !_isFiniteF32(pv.height) ||
          pv.height < 0 ||
          !_isFiniteF32(pv.borderRadius)) {
        return null;
      }
      flags |= nvSpecFlagHasPreview;
    }
    if (spec.accessories.length > nvContextMenuMaxAccessories) return null;
    for (final acc in spec.accessories) {
      if (acc.nodeId == 0 || !_isFiniteF32(acc.offsetX) || !_isFiniteF32(acc.offsetY)) return null;
    }
    if (spec.accessories.isNotEmpty) flags |= nvSpecFlagHasAccessories;

    pushU32(nvContextMenuWireVersion);
    pushU32(flags);
    pushU32(spec.accessories.length);
    pushU32(pv.customNodeId);
    pushF32(pv.width);
    pushF32(pv.height);
    pushF32(pv.borderRadius);
    pushU32(pv.commitStyle.index);
    for (final acc in spec.accessories) {
      final packed = acc.location.wire |
          (acc.edge.wire << 8) |
          (acc.alignment.wire << 16) |
          ((acc.interactive ? 1 : 0) << 24);
      pushU32(acc.nodeId);
      pushU32(packed);
      pushF32(acc.offsetX);
      pushF32(acc.offsetY);
    }
    if (!pushStr(spec.title)) return null;
    pushU32(spec.items.length);
    final total = <int>[0];
    if (!encodeItems(spec.items, 0, total)) return null;
    return out.toBytes();
  }

  static List<NvContextMenuItem>? _decodeItems(
    Uint8List bytes,
    ByteData bd,
    int totalWords,
    List<int> pos,
    int count,
    int depth,
    List<int> total, {
    required bool allowDeferred,
  }) {
    if (depth > nvContextMenuMaxDepth) return null;
    final out = <NvContextMenuItem>[];
    for (var i = 0; i < count; i++) {
      if (++total[0] > nvContextMenuMaxItems || pos[0] >= totalWords) return null;
      final kind = bd.getUint32(pos[0] * 4, Endian.little);
      pos[0]++;
      if (kind == nvMenuElementAction) {
        if (pos[0] + 3 > totalWords) return null;
        final id = bd.getUint32(pos[0] * 4, Endian.little);
        final attrs = bd.getUint32((pos[0] + 1) * 4, Endian.little);
        final state = NvMenuItemState.fromWire(bd.getUint32((pos[0] + 2) * 4, Endian.little));
        if ((attrs & ~nvActionAttrAll) != 0 || state == null) return null;
        pos[0] += 3;
        final title = _readStr(bytes, bd, totalWords, pos);
        final sub = _readStr(bytes, bd, totalWords, pos);
        final icon = _readStr(bytes, bd, totalWords, pos);
        if (title == null || sub == null || icon == null) return null;
        out.add(NvContextMenuItem.action(
          id: id,
          title: title,
          subtitle: sub,
          icon: icon,
          attributes: attrs,
          state: state,
        ));
      } else if (kind == nvMenuElementSubmenu) {
        if (pos[0] + 3 > totalWords || depth + 1 > nvContextMenuMaxDepth) return null;
        final id = bd.getUint32(pos[0] * 4, Endian.little);
        final opts = bd.getUint32((pos[0] + 1) * 4, Endian.little);
        final childCount = bd.getUint32((pos[0] + 2) * 4, Endian.little);
        if ((opts & ~nvSubmenuOptAll) != 0) return null;
        pos[0] += 3;
        final title = _readStr(bytes, bd, totalWords, pos);
        final sub = _readStr(bytes, bd, totalWords, pos);
        final icon = _readStr(bytes, bd, totalWords, pos);
        if (title == null || sub == null || icon == null) return null;
        final kids = _decodeItems(
          bytes,
          bd,
          totalWords,
          pos,
          childCount,
          depth + 1,
          total,
          allowDeferred: allowDeferred,
        );
        if (kids == null) return null;
        out.add(NvContextMenuItem.submenu(
          id: id,
          title: title,
          subtitle: sub,
          icon: icon,
          options: opts,
          children: List<NvContextMenuItem>.unmodifiable(kids),
        ));
      } else if (kind == nvMenuElementSeparator) {
        out.add(const NvContextMenuItem.separator());
      } else if (kind == nvMenuElementDeferred) {
        if (!allowDeferred || pos[0] >= totalWords) return null;
        final defId = bd.getUint32(pos[0] * 4, Endian.little);
        pos[0]++;
        out.add(NvContextMenuItem.deferred(deferredId: defId));
      } else {
        return null;
      }
    }
    return out;
  }

  static String? _readStr(Uint8List bytes, ByteData bd, int totalWords, List<int> pos) {
    if (pos[0] >= totalWords) return null;
    final byteLen = bd.getUint32(pos[0] * 4, Endian.little);
    pos[0]++;
    if (byteLen > nvContextMenuMaxStrBytes) return null;
    final strWords = (byteLen + 3) ~/ 4;
    if (strWords > totalWords - pos[0]) return null;
    final start = pos[0] * 4;
    final paddedEnd = start + strWords * 4;
    for (var i = start + byteLen; i < paddedEnd; i++) {
      if (bytes[i] != 0) return null;
    }
    try {
      final s = utf8.decode(bytes.sublist(start, start + byteLen), allowMalformed: false);
      pos[0] += strWords;
      return s;
    } on FormatException {
      return null;
    }
  }
}
