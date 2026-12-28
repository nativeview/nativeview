/// Pure-Dart flat-word binary codec (`NvContextMenuCodec`) for `nv.res.context_menu_spec` and
/// `nv.res.context_menu_deferred` (wire v3).
library;

import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;

import 'nv_context_menu_tables.generated.dart';
import 'spec.dart';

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
    const allFlags = nvSpecFlagHasPreview | nvSpecFlagHasAccessories | nvSpecFlagHasPreviewBgColor;
    if ((flags & ~allFlags) != 0) return null;
    final hasPreview = (flags & nvSpecFlagHasPreview) != 0;
    final hasAcc = (flags & nvSpecFlagHasAccessories) != 0;
    final hasPvBg = (flags & nvSpecFlagHasPreviewBgColor) != 0;
    if (hasPvBg && !hasPreview) return null;
    final accCount = bd.getUint32(8, Endian.little);
    if (accCount > nvContextMenuMaxAccessories ||
        (!hasAcc && accCount != 0) ||
        (hasAcc && accCount == 0)) {
      return null;
    }
    final elemSize = NvMenuElementSize.fromWire(bd.getUint32(12, Endian.little));
    if (elemSize == null) return null;

    final pvNode = bd.getUint32(16, Endian.little);
    final pvTarget = bd.getUint32(20, Endian.little);
    final pvW = bd.getFloat32(24, Endian.little);
    final pvH = bd.getFloat32(28, Endian.little);
    final pvR = bd.getFloat32(32, Endian.little);
    final pvBg = bd.getUint32(36, Endian.little);
    final pvMeta = bd.getUint32(40, Endian.little);
    final commit = NvPreviewCommitStyle.fromWire(pvMeta & 0xFF);
    final sizeMode = NvPreviewSize.fromWire((pvMeta >> 8) & 0xFF);
    if (!pvW.isFinite ||
        pvW < 0 ||
        !pvH.isFinite ||
        pvH < 0 ||
        !pvR.isFinite ||
        commit == null ||
        sizeMode == null ||
        (pvMeta >> 16) != 0) {
      return null;
    }

    final pv = hasPreview
        ? NvContextMenuPreviewConfig(
            customNodeId: pvNode,
            targetNodeId: pvTarget,
            width: pvW,
            height: pvH,
            borderRadius: pvR,
            backgroundColor: hasPvBg ? pvBg : null,
            commitStyle: commit,
            sizeMode: sizeMode,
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
      final packedTr = bd.getUint32((pos[0] + 4) * 4, Endian.little);
      pos[0] += nvContextMenuAccessoryWords;
      final loc = NvAccessoryLocation.fromWire(packed & 0xFF);
      final edge = NvAccessoryEdge.fromWire((packed >> 8) & 0xFF);
      final align = NvAccessoryAlignment.fromWire((packed >> 16) & 0xFF);
      final interactiveRaw = (packed >> 24) & 0xFF;
      final transition = NvAccessoryTransition.fromWire(packedTr & 0xFF);
      final trReserved = (packedTr >> 8) & 0xFF;
      final delayMs = (packedTr >> 16) & 0xFFFF;
      if (nodeId == 0 ||
          loc == null ||
          edge == null ||
          align == null ||
          interactiveRaw > 1 ||
          !ox.isFinite ||
          !oy.isFinite ||
          transition == null ||
          trReserved != 0 ||
          delayMs > nvContextMenuMaxTransitionDelayMs) {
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
        transition: transition,
        transitionDelayMs: delayMs,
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
      preferredElementSize: elemSize,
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
          final packed = it.state.wire |
              (it.iconRendering.wire << 8) |
              ((it.iconColor != null ? 1 : 0) << 16);
          pushU32(it.id);
          pushU32(it.flags);
          pushU32(packed);
          pushU32(it.iconColor ?? 0);
          if (!pushStr(it.title) || !pushStr(it.subtitle) || !pushStr(it.icon)) return false;
        } else if (it.kind == nvMenuElementSubmenu) {
          if ((it.flags & ~nvSubmenuOptAll) != 0 || depth + 1 > nvContextMenuMaxDepth) return false;
          final packed = it.preferredElementSize.wire |
              (it.iconRendering.wire << 8) |
              ((it.iconColor != null ? 1 : 0) << 16);
          pushU32(it.id);
          pushU32(it.flags);
          pushU32(it.children.length);
          pushU32(packed);
          pushU32(it.iconColor ?? 0);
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
      if (pv.backgroundColor != null) flags |= nvSpecFlagHasPreviewBgColor;
    }
    if (spec.accessories.length > nvContextMenuMaxAccessories) return null;
    for (final acc in spec.accessories) {
      if (acc.nodeId == 0 ||
          !_isFiniteF32(acc.offsetX) ||
          !_isFiniteF32(acc.offsetY) ||
          acc.transitionDelayMs < 0 ||
          acc.transitionDelayMs > nvContextMenuMaxTransitionDelayMs) {
        return null;
      }
    }
    if (spec.accessories.isNotEmpty) flags |= nvSpecFlagHasAccessories;

    final pvMeta = pv.commitStyle.wire | (pv.sizeMode.wire << 8);
    pushU32(nvContextMenuWireVersion);
    pushU32(flags);
    pushU32(spec.accessories.length);
    pushU32(spec.preferredElementSize.wire);
    pushU32(pv.customNodeId);
    pushU32(pv.targetNodeId);
    pushF32(pv.width);
    pushF32(pv.height);
    pushF32(pv.borderRadius);
    pushU32(pv.backgroundColor ?? 0);
    pushU32(pvMeta);
    for (final acc in spec.accessories) {
      final packed = acc.location.wire |
          (acc.edge.wire << 8) |
          (acc.alignment.wire << 16) |
          ((acc.interactive ? 1 : 0) << 24);
      final packedTr = acc.transition.wire | (acc.transitionDelayMs << 16);
      pushU32(acc.nodeId);
      pushU32(packed);
      pushF32(acc.offsetX);
      pushF32(acc.offsetY);
      pushU32(packedTr);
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
        if (pos[0] + 4 > totalWords) return null;
        final id = bd.getUint32(pos[0] * 4, Endian.little);
        final attrs = bd.getUint32((pos[0] + 1) * 4, Endian.little);
        final packed = bd.getUint32((pos[0] + 2) * 4, Endian.little);
        final rawColor = bd.getUint32((pos[0] + 3) * 4, Endian.little);
        final state = NvMenuItemState.fromWire(packed & 0xFF);
        final rendering = NvMenuIconRenderingMode.fromWire((packed >> 8) & 0xFF);
        final hasColor = (packed >> 16) & 0xFF;
        final reserved = (packed >> 24) & 0xFF;
        if ((attrs & ~nvActionAttrAll) != 0 ||
            state == null ||
            rendering == null ||
            hasColor > 1 ||
            reserved != 0 ||
            (hasColor == 0 && rawColor != 0)) {
          return null;
        }
        pos[0] += 4;
        final title = _readStr(bytes, bd, totalWords, pos);
        final sub = _readStr(bytes, bd, totalWords, pos);
        final icon = _readStr(bytes, bd, totalWords, pos);
        if (title == null || sub == null || icon == null) return null;
        out.add(NvContextMenuItem.action(
          id: id,
          title: title,
          subtitle: sub,
          icon: icon,
          iconColor: hasColor != 0 ? rawColor : null,
          iconRendering: rendering,
          attributes: attrs,
          state: state,
        ));
      } else if (kind == nvMenuElementSubmenu) {
        const submenuPrefixLen = 5;
        if (pos[0] + submenuPrefixLen > totalWords || depth + 1 > nvContextMenuMaxDepth) return null;
        final id = bd.getUint32(pos[0] * 4, Endian.little);
        final opts = bd.getUint32((pos[0] + 1) * 4, Endian.little);
        final childCount = bd.getUint32((pos[0] + 2) * 4, Endian.little);
        final packed = bd.getUint32((pos[0] + 3) * 4, Endian.little);
        final rawColor = bd.getUint32((pos[0] + 4) * 4, Endian.little);
        final elemSize = NvMenuElementSize.fromWire(packed & 0xFF);
        final rendering = NvMenuIconRenderingMode.fromWire((packed >> 8) & 0xFF);
        final hasColor = (packed >> 16) & 0xFF;
        final reserved = (packed >> 24) & 0xFF;
        if ((opts & ~nvSubmenuOptAll) != 0 ||
            elemSize == null ||
            rendering == null ||
            hasColor > 1 ||
            reserved != 0 ||
            (hasColor == 0 && rawColor != 0)) {
          return null;
        }
        pos[0] += 5;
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
          iconColor: hasColor != 0 ? rawColor : null,
          iconRendering: rendering,
          options: opts,
          preferredElementSize: elemSize,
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
