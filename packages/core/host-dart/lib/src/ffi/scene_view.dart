/// `dart:ffi` scene-view reader and native scratch helpers backing [RuntimeSession].
library;

import 'dart:ffi' as ffi;
import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_abi_ffi.generated.dart';
import '../generated/nv_runtime_abi.generated.dart';
import '../generated/scene_facts.generated.dart';
import '../codec/key64.dart';
import 'native_heap.dart';
import '../runtime/api.dart' show key64FromBits;
import '../scene/reader.dart';
import '../scene/table_reader.dart';
import '../codec/utf8.dart' show encodeUtf8CodePointAt, utf16UnitsAt;

/// Growable zero-filled native block reused across FFI calls (never shrinks).
final class NativeBlock {
  ffi.Pointer<ffi.Uint8> ptr = ffi.nullptr;
  int capacity = 0;

  ffi.Pointer<ffi.Uint8> reserve(int bytes) {
    if (bytes > capacity) {
      // Drop the old block first so a failed allocation never leaves a freed pointer behind
      // (a later `reserve` / `free` would free it twice).
      NativeHeap.free(ptr);
      ptr = ffi.nullptr;
      capacity = 0;
      final size = bytes < 256 ? 256 : bytes * 2;
      ptr = NativeHeap.zeroed<ffi.Uint8>(size);
      capacity = size;
    }
    return ptr;
  }

  /// Like [reserve], but copies `[0..preserveLen)` into the newly allocated block before freeing
  /// the old pointer so direct in-place encoders never read freed memory when growing.
  ffi.Pointer<ffi.Uint8> reservePreserve(int bytes, int preserveLen) {
    if (bytes > capacity) {
      final size = bytes < 256 ? 256 : bytes * 2;
      final next = NativeHeap.zeroed<ffi.Uint8>(size);
      if (preserveLen > 0 && ptr != ffi.nullptr) {
        next.asTypedList(preserveLen).setRange(0, preserveLen, ptr.asTypedList(preserveLen));
      }
      NativeHeap.free(ptr);
      ptr = next;
      capacity = size;
    }
    return ptr;
  }

  void free() {
    NativeHeap.free(ptr);
    ptr = ffi.nullptr;
    capacity = 0;
  }
}

/// Encodes [s] into `out[o ..]` in place (lone surrogates throw); returns the end offset.
int encodeUtf8Into(String s, Uint8List out, int o) {
  for (var i = 0; i < s.length; i += utf16UnitsAt(s, i)) {
    o = encodeUtf8CodePointAt(s, i, out, o);
  }
  return o;
}

/// Per-session cache of [TableReader] wrappers reused across frames whenever a table's slab
/// pointers and counts are unchanged (eliminates per-frame `ByteData` / `TableReader` churn).
final class SceneTablePool {
  final Map<int, _CachedTable> _bySlot = <int, _CachedTable>{};

  TableReader? lookup(NvTableView t) {
    final c = _bySlot[t.slot];
    if (c == null) return null;
    if (c.keyLo == t.keyLo &&
        c.keyHi == t.keyHi &&
        c.words == t.words &&
        c.rowCount == t.rowCount &&
        c.rowsAddr == t.rows.address &&
        c.ownersAddr == t.owners.address &&
        c.dirtyOwnersAddr == t.dirtyOwners.address &&
        c.dirtyCount == t.dirtyCount &&
        c.detachedOwnersAddr == t.detachedOwners.address &&
        c.detachedCount == t.detachedCount &&
        c.rowIndexDirAddr == t.rowIndexDir.address &&
        c.rowIndexDirLen == t.rowIndexDirLen &&
        c.rowIndexPagesAddr == t.rowIndexPages.address &&
        c.rowIndexPageCount == t.rowIndexPageCount) {
      return c.reader;
    }
    return null;
  }

  void store(NvTableView t, TableReader reader) {
    _bySlot[t.slot] = _CachedTable(t, reader);
  }

  void reset() => _bySlot.clear();
}

final class _CachedTable {
  _CachedTable(NvTableView t, this.reader)
      : keyLo = t.keyLo,
        keyHi = t.keyHi,
        words = t.words,
        rowCount = t.rowCount,
        rowsAddr = t.rows.address,
        ownersAddr = t.owners.address,
        dirtyOwnersAddr = t.dirtyOwners.address,
        dirtyCount = t.dirtyCount,
        detachedOwnersAddr = t.detachedOwners.address,
        detachedCount = t.detachedCount,
        rowIndexDirAddr = t.rowIndexDir.address,
        rowIndexDirLen = t.rowIndexDirLen,
        rowIndexPagesAddr = t.rowIndexPages.address,
        rowIndexPageCount = t.rowIndexPageCount;

  final int keyLo, keyHi, words, rowCount;
  final int rowsAddr, ownersAddr, dirtyOwnersAddr, dirtyCount;
  final int detachedOwnersAddr, detachedCount;
  final int rowIndexDirAddr, rowIndexDirLen, rowIndexPagesAddr, rowIndexPageCount;
  final TableReader reader;
}

/// Wraps a borrowed `NvSceneView` as a validated [SceneReader] (zero copy).
///
/// Throws [SceneException] for null slabs with non-zero counts, invalid table word counts, or
/// any [SceneReader] validation failure.
SceneReader readScene(
  NvSceneView v, {
  SceneValidationCache? validationCache,
  SceneTablePool? tablePool,
}) {
  try {
    return _readSceneImpl(v, validationCache, tablePool);
  } catch (_) {
    validationCache?.reset();
    tablePool?.reset();
    rethrow;
  }
}

SceneReader _readSceneImpl(
  NvSceneView v,
  SceneValidationCache? validationCache,
  SceneTablePool? tablePool,
) {
  // A non-empty slab must be non-NULL, aligned for its element type, and its byte size must fit
  // the ABI's 32-bit lengths: a hostile `count * stride` never reaches `asTypedList`.
  ffi.Pointer<T> require<T extends ffi.NativeType>(ffi.Pointer<T> p, int count, int elemBytes, String what,
      {int align = 4}) {
    if (count > 0 && p.address == 0) {
      throw SceneException(SceneErrorKind.missingSlab, '$what is NULL with count $count');
    }
    if (p.address % align != 0) {
      throw SceneException(SceneErrorKind.missingSlab, '$what is not $align-byte aligned');
    }
    if (count > 0xFFFFFFFF ~/ elemBytes) {
      throw SceneException(SceneErrorKind.missingSlab, '$what: $count x $elemBytes bytes exceeds 32 bits');
    }
    return p;
  }

  final cap = v.nodeCapacity;
  final rows = cap == 0
      ? Uint32List(0)
      : require(v.rows, cap, nodeRowWords * 4, 'rows').cast<ffi.Uint32>().asTypedList(cap * nodeRowWords);
  final rects = cap == 0
      ? Float32List(0)
      : require(v.rects, cap, layoutRectFloats * 4, 'rects').cast<ffi.Float>().asTypedList(cap * layoutRectFloats);
  Uint32List u32s(ffi.Pointer<ffi.Uint32> p, int n, String what, [int words = 1]) =>
      n == 0 ? Uint32List(0) : require(p, n, words * 4, what).asTypedList(n * words);

  // `NvSceneFact` (`u64` id first) is 8-byte aligned; each entry's bytes are checked here and
  // its id, stride, count and elements by the generated `SceneFacts.resolve`.
  if (v.factCount > nvSceneFactMax) {
    throw SceneException(SceneErrorKind.invalidSceneFact, '${v.factCount} facts > $nvSceneFactMax');
  }
  final factsPtr = v.factCount == 0
      ? ffi.nullptr.cast<NvSceneFact>()
      : require(v.facts, v.factCount, ffi.sizeOf<NvSceneFact>(), 'facts', align: 4);
  final facts = List<SceneFactEntry>.generate(v.factCount, (i) {
    final f = (factsPtr + i).ref;
    final id = key64FromBits(f.factId);
    final bytes = f.count * f.stride;
    final data = bytes == 0 ? Uint8List(0) : require(f.data, bytes, 1, 'fact $i data', align: 1).asTypedList(bytes);
    return SceneFactEntry(id.lo, id.hi, f.stride, f.count, data);
  }, growable: false);

  // `NvTableView` holds 40 bytes of `u32` fields plus 6 pointers, so its ABI alignment is
  // `alignof(void*)` (4 on 32-bit targets, 8 on 64-bit targets).
  final tableAlign = ffi.sizeOf<ffi.Pointer<ffi.Void>>();
  final tablesPtr = v.tableCount == 0
      ? ffi.nullptr.cast<NvTableView>()
      : require(v.tables, v.tableCount, ffi.sizeOf<NvTableView>(), 'tables', align: tableAlign);
  final tables = List<TableReader>.generate(v.tableCount, (i) {
    final t = (tablesPtr + i).ref;
    if (t.words < 1 || t.words > maxTableWords) {
      throw SceneException(SceneErrorKind.invalidTable, 'table $i: words ${t.words} outside 1..=$maxTableWords');
    }
    final cached = tablePool?.lookup(t);
    if (cached != null) return cached;
    try {
      final reader = TableReader(
        key: Key64(t.keyLo, t.keyHi),
        slot: t.slot,
        words: t.words,
        rowCount: t.rowCount,
        rows: ByteData.sublistView(u32s(t.rows, t.rowCount, 'table $i rows', t.words)),
        owners: t.owners.address == 0 ? null : ByteData.sublistView(u32s(t.owners, t.rowCount, 'table $i owners')),
        dirtyOwners: ByteData.sublistView(u32s(t.dirtyOwners, t.dirtyCount, 'table $i dirtyOwners')),
        dirtyCount: t.dirtyCount,
        detachedOwners: ByteData.sublistView(u32s(t.detachedOwners, t.detachedCount, 'table $i detachedOwners')),
        detachedCount: t.detachedCount,
        rowIndexDir: ByteData.sublistView(u32s(t.rowIndexDir, t.rowIndexDirLen, 'table $i rowIndexDir')),
        rowIndexPages: ByteData.sublistView(
            u32s(t.rowIndexPages, t.rowIndexPageCount, 'table $i rowIndexPages', nvRowIndexPageLen)),
      );
      tablePool?.store(t, reader);
      return reader;
    } on ArgumentError catch (e) {
      throw SceneException(SceneErrorKind.invalidTable, 'table $i: ${e.message}');
    }
  }, growable: false);

  return SceneReader(
    expectedSchema: nvRuntimeSchemaHash,
    schemaHash: key64FromBits(v.schemaHash),
    frameId: key64FromBits(v.frameId),
    nodeCapacity: cap,
    rows: rows,
    rects: rects,
    textSlab: v.textSlabLen == 0
        ? Uint8List(0)
        : require(v.textSlab, v.textSlabLen, 1, 'textSlab', align: 1).asTypedList(v.textSlabLen),
    childrenSlab: u32s(v.childrenSlab, v.childrenSlabLen, 'childrenSlab'),
    dirtyIndices: u32s(v.dirtyIndices, v.dirtyCount, 'dirtyIndices'),
    removedIds: u32s(v.removedIds, v.removedCount, 'removedIds'),
    facts: facts,
    tables: tables,
    scrollOffsets: v.scrollCount == 0
        ? null
        : require(v.scrollOffsets, v.scrollCount, scrollOffsetWords * 4, 'scrollOffsets')
            .cast<ffi.Uint32>()
            .asTypedList(v.scrollCount * scrollOffsetWords),
    sceneEpoch: v.sceneEpoch,
    textSlabEpoch: key64FromBits(v.textSlabEpoch),
    paragraphEpoch: key64FromBits(v.paragraphEpoch),
    dirtyResources: u32s(v.dirtyResources, v.dirtyResourceCount, 'dirtyResources'),
    movedIndices: u32s(v.movedIndices, v.movedCount, 'movedIndices'),
    nodeToParagraph: (v.paragraphCount == 0 && v.nodeToParagraph.address == 0)
        ? null
        : u32s(v.nodeToParagraph, cap, 'nodeToParagraph'),
    paragraphs: v.paragraphCount == 0
        ? null
        : require(v.paragraphs, v.paragraphCount, paragraphSpanWords * 4, 'paragraphs')
            .cast<ffi.Uint32>()
            .asTypedList(v.paragraphCount * paragraphSpanWords),
    paragraphRuns: v.paragraphRunCount == 0
        ? null
        : require(v.paragraphRuns, v.paragraphRunCount, textRunWords * 4, 'paragraphRuns')
            .cast<ffi.Uint32>()
            .asTypedList(v.paragraphRunCount * textRunWords),
    paragraphText: v.paragraphTextLen == 0
        ? null
        : require(v.paragraphText, v.paragraphTextLen, 1, 'paragraphText', align: 1).asTypedList(v.paragraphTextLen),
    overlays: v.overlayCount == 0
        ? null
        : require(v.overlays, v.overlayCount, overlayItemWords * 4, 'overlays')
            .cast<ffi.Uint32>()
            .asTypedList(v.overlayCount * overlayItemWords),
    validationCache: validationCache,
    textSlabAddr: v.textSlab.address,
    nodeToParagraphAddr: v.nodeToParagraph.address,
    paragraphsAddr: v.paragraphs.address,
    paragraphRunsAddr: v.paragraphRuns.address,
    paragraphTextAddr: v.paragraphText.address,
  );
}
