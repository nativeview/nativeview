/// Validated zero-copy reader over one borrowed `NveSceneView` frame.
///
/// Mirrors the C++ `nve::host::SceneReader`: construction validates the schema hash, every
/// slab against its count, the text slab's UTF-8, every dirty / moved index, the scroll-offset
/// order, and every published table once, in O(changed + tables) (never O(capacity)); a node's
/// child range is checked when [children] reads it. Later reads are plain typed-list loads. Native hosts
/// wrap the borrowed pointers with `Pointer.asTypedList` (`package:nve_host/nve_host_ffi.dart`);
/// tests and web hosts pass ordinary typed lists.
library;

import 'dart:typed_data';

import 'generated/nve_abi_const.generated.dart'
    show
        nveOverlayFlagBackdropScrim,
        nveOverlayFlagCloseOnEscape,
        nveOverlayFlagLightDismiss,
        nveOverlayFlagMask,
        nveOverlayFlagModal,
        nveOverlayItemSize,
        nveOverlayLayerMax,
        nveTopLayerStateHidden,
        nveTopLayerStateHoisted,
        nveTopLayerStateNone;
import 'key64.dart';
import 'paragraph_slabs.dart';
import 'table_reader.dart';
import 'utf8.dart';

export 'paragraph_slabs.dart';

enum SceneErrorKind {
  schemaMismatch,
  missingSlab,
  invalidUtf8,
  invalidTable,
  invalidParagraph,
  invalidCommand,
  invalidOverlay,
  invalidTopLayerState,
}

final class SceneException implements Exception {
  const SceneException(this.kind, this.message);

  final SceneErrorKind kind;
  final String message;

  @override
  String toString() => 'SceneException(${kind.name}): $message';
}

/// `u32` words per `NveNodeRow` (32 bytes).
const int nodeRowWords = 8;

/// `f32` values per `NveLayoutRect` (16 bytes).
const int layoutRectFloats = 4;

/// `u32` words per `NveScrollOffset` (`node_id`, `x` bits, `y` bits; 12 bytes).
const int scrollOffsetWords = 3;

/// `u32` words per `NveParagraphSpan` (32 bytes).
const int paragraphSpanWords = 8;

/// `u32` words per `NveTextRun` (48 bytes).
const int textRunWords = 12;

/// `u32` words per `NveTableCommand` (24 bytes).
const int tableCommandWords = 6;

/// `u32` words per `NveOverlayItem`.
const int overlayItemWords = nveOverlayItemSize ~/ 4;

/// Decoded `NveOverlayItem` descriptor in viewport coordinates.
final class OverlayItem {
  const OverlayItem({
    required this.nodeId,
    required this.x,
    required this.y,
    required this.width,
    required this.height,
    required this.flags,
    required this.layer,
    required this.backdropColor,
    required this.anchorNodeId,
  });

  final int nodeId;
  final double x;
  final double y;
  final double width;
  final double height;
  final int flags;
  final int layer;

  /// Scrim color, RGBA8888 `r | g<<8 | b<<16 | a<<24`.
  final int backdropColor;

  /// Live `NodeId` of the resolved anchor, `0` when unanchored.
  final int anchorNodeId;

  bool get isModal => (flags & nveOverlayFlagModal) != 0;
  bool get hasBackdropScrim => (flags & nveOverlayFlagBackdropScrim) != 0;
  bool get lightDismiss => (flags & nveOverlayFlagLightDismiss) != 0;

  /// Hosts forward `Escape` / Back as a `KeyDown`; the runtime closes the topmost escapable overlay.
  bool get closeOnEscape => (flags & nveOverlayFlagCloseOnEscape) != 0;
}

/// Decoded `NveTableCommand` descriptor.
final class TableCommand {
  const TableCommand({
    required this.tableKey,
    required this.node,
    required this.op,
    required this.payloadOff,
    required this.payloadLen,
  });

  final Key64 tableKey;
  final int node;
  final int op;
  final int payloadOff;
  final int payloadLen;
}

/// Sentinel in `node_to_paragraph` meaning the node is not a paragraph root.
const int paragraphNone = 0xFFFFFFFF;

/// `NveParagraphSpan.flags`: text slice lives zero-copy in `text_slab`.
const int paragraphFlagStoreTextSlab = 1 << 0;

/// Raw `NodeId` of every surface root (index 1, generation 0).
const int rootNodeId = 1;

/// `NveNodeRow.primary_slot` of a plain container.
const int primarySlotNone = 0xFF;

/// Highest table slot a 128-bit `table_set` can address.
const int maxTableSlots = 128;

const int _parentWord = 4;
const int _childOffWord = 5;
const int _childLenWord = 6;
const int _packedWord = 7; // generation | primary_slot << 8 | effects << 16 | flags << 24
const int _flagLive = 1;
const int _flagInline = 2;

final class SceneReader {
  /// Throws [SceneException] when any slab, dirty / moved index, scroll order, or table is invalid.
  SceneReader({
    required Key64 expectedSchema,
    required Key64 schemaHash,
    required this.frameId,
    required this.nodeCapacity,
    required Uint32List rows,
    required Float32List rects,
    required Uint8List textSlab,
    required Uint32List childrenSlab,
    required Uint32List dirtyIndices,
    required Uint32List removedIds,
    required Uint8List topLayerStates,
    List<TableReader> tables = const <TableReader>[],
    Uint32List? scrollOffsets,
    this.sceneEpoch = 0,
    Uint32List? dirtyResources,
    Uint32List? movedIndices,
    Uint32List? nodeToParagraph,
    Uint32List? paragraphs,
    Uint32List? paragraphRuns,
    Uint8List? paragraphText,
    Uint32List? commands,
    Uint8List? commandBytes,
    Uint32List? overlays,
  })  : _rows = rows,
        movedIndices = movedIndices ?? Uint32List(0),
        dirtyResources = dirtyResources ?? Uint32List(0),
        _rects = rects,
        _scroll = scrollOffsets ?? Uint32List(0),
        _text = textSlab,
        _children = childrenSlab,
        _nodeToParagraph = nodeToParagraph ?? Uint32List(0),
        _paragraphs = paragraphs ?? Uint32List(0),
        _paragraphRuns = paragraphRuns ?? Uint32List(0),
        _paragraphText = paragraphText ?? Uint8List(0),
        _commands = commands ?? Uint32List(0),
        _commandBytes = commandBytes ?? Uint8List(0),
        _overlays = overlays ?? Uint32List(0),
        _topLayerStates = topLayerStates,
        dirtyIndices = dirtyIndices,
        removedIds = removedIds,
        tables = List<TableReader>.unmodifiable(tables),
        _bySlot = List<TableReader?>.filled(maxTableSlots, null) {
    if (schemaHash != expectedSchema) {
      throw SceneException(SceneErrorKind.schemaMismatch, 'expected $expectedSchema, got $schemaHash');
    }
    // Division, never `nodeCapacity * words`: a hostile count cannot wrap the 64-bit VM `int`
    // (or dart2js's 53-bit doubles). Slots are 24-bit `NodeId` indices.
    if (nodeCapacity < 0 ||
        nodeCapacity > nodeIndexMask + 1 ||
        rows.length ~/ nodeRowWords < nodeCapacity ||
        rects.length ~/ layoutRectFloats < nodeCapacity) {
      throw SceneException(SceneErrorKind.missingSlab,
          'rows (${rows.length} words) / rects (${rects.length} floats) cannot hold $nodeCapacity nodes');
    }
    if (!isValidUtf8(textSlab)) {
      throw const SceneException(SceneErrorKind.invalidUtf8, 'textSlab');
    }
    if (_paragraphText.isNotEmpty && !isValidUtf8(_paragraphText)) {
      throw const SceneException(SceneErrorKind.invalidUtf8, 'paragraphText');
    }
    if (_paragraphs.length % paragraphSpanWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'paragraphs has ${_paragraphs.length} words, not a multiple of $paragraphSpanWords');
    }
    if (_paragraphRuns.length % textRunWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'paragraphRuns has ${_paragraphRuns.length} words, not a multiple of $textRunWords');
    }
    if (_paragraphs.isNotEmpty && _nodeToParagraph.length < nodeCapacity) {
      throw SceneException(SceneErrorKind.missingSlab,
          'nodeToParagraph (${_nodeToParagraph.length}) shorter than capacity $nodeCapacity');
    }
    _paragraphRunsF = Float32List.sublistView(_paragraphRuns);
    final pCount = paragraphCount;
    final rCount = paragraphRunCount;
    for (var i = 0; i < _nodeToParagraph.length && i < nodeCapacity; i++) {
      final slot = _nodeToParagraph[i];
      if (slot != paragraphNone && slot >= pCount) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'nodeToParagraph[$i] = $slot >= $pCount');
      }
    }
    for (var p = 0; p < pCount; p++) {
      final pb = p * paragraphSpanWords;
      final tOff = _paragraphs[pb + 1];
      final tLen = _paragraphs[pb + 2];
      final rOff = _paragraphs[pb + 3];
      final rLen = _paragraphs[pb + 4];
      final flags = (_paragraphs[pb + 7] >>> 8) & 0xFF;
      final slab = (flags & paragraphFlagStoreTextSlab) != 0 ? _text : _paragraphText;
      if (tOff > slab.length || tLen > slab.length - tOff || !_isBoundaryIn(slab, tOff) || !_isBoundaryIn(slab, tOff + tLen)) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p text [$tOff, +$tLen) outside ${slab.length}');
      }
      if (rOff > rCount || rLen > rCount - rOff || (tLen == 0 && rLen > 0)) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p runs [$rOff, +$rLen) outside $rCount');
      }
      var cursor = 0;
      for (var k = 0; k < rLen; k++) {
        final rb = (rOff + k) * textRunWords;
        final rtOff = _paragraphRuns[rb];
        final rtLen = _paragraphRuns[rb + 1];
        if (rtOff != cursor || rtLen > tLen - cursor) {
          throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k non-contiguous [$rtOff, +$rtLen)');
        }
        cursor += rtLen;
        if (!_isBoundaryIn(slab, tOff + cursor)) {
          throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k splits UTF-8 code point');
        }
        final ffOff = _paragraphRuns[rb + 8];
        final ffLen = _paragraphRuns[rb + 9];
        if (ffOff > _text.length || ffLen > _text.length - ffOff || !_isBoundary(ffOff) || !_isBoundary(ffOff + ffLen)) {
          throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p run $k fontFamily [$ffOff, +$ffLen)');
        }
      }
      if (cursor != tLen) {
        throw SceneException(SceneErrorKind.invalidParagraph, 'paragraph $p runs cover $cursor of $tLen bytes');
      }
    }
    for (final (what, indices) in [('dirty', dirtyIndices), ('moved', this.movedIndices)]) {
      for (final index in indices) {
        if (index >= nodeCapacity) {
          throw SceneException(SceneErrorKind.missingSlab, '$what index $index >= capacity $nodeCapacity');
        }
      }
    }
    for (final t in this.tables) {
      if (t.slot < 0 || t.slot >= maxTableSlots || _bySlot[t.slot] != null) {
        throw SceneException(SceneErrorKind.invalidTable, 'table ${t.key} slot ${t.slot} invalid or duplicated');
      }
      _bySlot[t.slot] = t;
    }
    if (_scroll.length % scrollOffsetWords != 0) {
      throw SceneException(SceneErrorKind.missingSlab, 'scrollOffsets has ${_scroll.length} words, not a multiple of 3');
    }
    _scrollF = Float32List.sublistView(_scroll);
    var previous = 0;
    for (var i = 0; i < _scroll.length; i += scrollOffsetWords) {
      final id = _scroll[i];
      if (id <= previous) {
        throw SceneException(SceneErrorKind.missingSlab, 'scroll offset node ids not strictly ascending at $id');
      }
      previous = id;
    }
    for (var i = 1; i < this.dirtyResources.length; i++) {
      if (this.dirtyResources[i] <= this.dirtyResources[i - 1]) {
        throw SceneException(
            SceneErrorKind.missingSlab, 'dirty resource ids not strictly ascending at ${this.dirtyResources[i]}');
      }
    }
    if (_commands.length % tableCommandWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'commands has ${_commands.length} words, not a multiple of $tableCommandWords');
    }
    final cmdCount = commandCount;
    for (var i = 0; i < cmdCount; i++) {
      final b = i * tableCommandWords;
      final off = _commands[b + 4];
      final len = _commands[b + 5];
      if (off > _commandBytes.length || len > _commandBytes.length - off) {
        throw SceneException(
            SceneErrorKind.invalidCommand, 'command $i payload [$off, +$len) outside ${_commandBytes.length}');
      }
    }
    if (_overlays.length % overlayItemWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'overlays has ${_overlays.length} words, not a multiple of $overlayItemWords');
    }
    _overlaysF = Float32List.sublistView(_overlays);
    if (_topLayerStates.length < nodeCapacity) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'topLayerStates has ${_topLayerStates.length} bytes < nodeCapacity $nodeCapacity');
    }
    for (var i = 0; i < nodeCapacity; i++) {
      if (_topLayerStates[i] > nveTopLayerStateHidden) {
        throw SceneException(SceneErrorKind.invalidTopLayerState, 'topLayerStates[$i] = ${_topLayerStates[i]}');
      }
    }
    final ovCount = overlayCount;
    for (var i = 0; i < ovCount; i++) {
      final b = i * overlayItemWords;
      final nid = _overlays[b];
      if (indexOf(nid) < 0) {
        throw SceneException(SceneErrorKind.invalidOverlay, 'overlay $i node $nid not live or stale generation');
      }
      final anchor = _overlays[b + 7];
      if (anchor != 0 && indexOf(anchor) < 0) {
        throw SceneException(SceneErrorKind.invalidOverlay, 'overlay $i anchor $anchor not live or stale generation');
      }
      final ox = _overlaysF[b + 1];
      final oy = _overlaysF[b + 2];
      final ow = _overlaysF[b + 3];
      final oh = _overlaysF[b + 4];
      if (!ox.isFinite || !oy.isFinite || !ow.isFinite || !oh.isFinite || ow < 0 || oh < 0) {
        throw SceneException(SceneErrorKind.invalidOverlay, 'overlay $i invalid rect');
      }
      final w5 = _overlays[b + 5];
      final flags = w5 & 0xFFFF;
      final layer = (w5 >>> 16) & 0xFF;
      final pad = (w5 >>> 24) & 0xFF;
      if (layer > nveOverlayLayerMax || pad != 0 || (flags & ~nveOverlayFlagMask) != 0) {
        throw SceneException(SceneErrorKind.invalidOverlay, 'overlay $i invalid flags/layer/pad');
      }
      if (_topLayerStates[nid & nodeIndexMask] != nveTopLayerStateHoisted) {
        throw SceneException(SceneErrorKind.invalidTopLayerState, 'overlay $i node $nid not hoisted');
      }
    }
  }

  /// Exact 64-bit frame counter.
  final Key64 frameId;

  /// Slot capacity of rows / rects (slot 0 is the reserved null node).
  final int nodeCapacity;

  /// Node indices modified on [frameId] (all `< nodeCapacity`).
  final Uint32List dirtyIndices;

  /// Live node indices not in [dirtyIndices] whose geometry alone changed on [frameId] (absolute
  /// rect, or origin relative to the parent's): re-apply only position / size (all `< nodeCapacity`).
  final Uint32List movedIndices;

  /// Raw `NodeId`s removed on [frameId].
  final Uint32List removedIds;

  /// Bumped on every runtime scene reset: node / resource ids and caches of an earlier epoch are stale.
  final int sceneEpoch;

  /// Live resource ids (re)defined on [frameId] (created, recycled, rewritten in place): caches
  /// keyed by resource id drop exactly these.
  final Uint32List dirtyResources;

  final List<TableReader> tables;

  final Uint32List _rows;
  final Float32List _rects;
  final Uint8List _text;
  final Uint32List _children;
  final Uint32List _scroll;
  late final Float32List _scrollF;
  final Uint32List _nodeToParagraph;
  final Uint32List _paragraphs;
  final Uint32List _paragraphRuns;
  late final Float32List _paragraphRunsF;
  final Uint8List _paragraphText;
  final Uint32List _commands;
  final Uint8List _commandBytes;
  final Uint32List _overlays;
  late final Float32List _overlaysF;
  final Uint8List _topLayerStates;
  final List<TableReader?> _bySlot;

  Uint8List get textSlab => _text;
  int get paragraphCount => _paragraphs.length ~/ paragraphSpanWords;
  int get paragraphRunCount => _paragraphRuns.length ~/ textRunWords;
  Uint8List get paragraphTextSlab => _paragraphText;
  int get commandCount => _commands.length ~/ tableCommandWords;
  Uint8List get commandBytesSlab => _commandBytes;
  int get overlayCount => _overlays.length ~/ overlayItemWords;

  OverlayItem overlayAt(int index) {
    if (index < 0 || index >= overlayCount) {
      throw RangeError('overlay $index outside $overlayCount');
    }
    final b = index * overlayItemWords;
    final w5 = _overlays[b + 5];
    return OverlayItem(
      nodeId: _overlays[b],
      x: _overlaysF[b + 1],
      y: _overlaysF[b + 2],
      width: _overlaysF[b + 3],
      height: _overlaysF[b + 4],
      flags: w5 & 0xFFFF,
      layer: (w5 >>> 16) & 0xFF,
      backdropColor: _overlays[b + 6],
      anchorNodeId: _overlays[b + 7],
    );
  }

  /// O(1) `NVE_TOP_LAYER_STATE_*` of packed [nodeId]: `HOISTED` for an open top-layer root,
  /// `HIDDEN` for a closed overlay root (keep its subtree alive but hidden), `NONE` otherwise and
  /// for stale or out-of-range ids. Hosts never walk ancestors.
  int topLayerState(int nodeId) {
    final index = nodeId & nodeIndexMask;
    if (index >= nodeCapacity || generation(index) != (nodeId >>> 24) & 0xFF) {
      return nveTopLayerStateNone;
    }
    return _topLayerStates[index];
  }

  OverlayItem? findOverlay(int nodeId) {
    final n = overlayCount;
    for (var i = 0; i < n; i++) {
      if (_overlays[i * overlayItemWords] == nodeId) {
        return overlayAt(i);
      }
    }
    return null;
  }

  TableCommand commandAt(int index) {
    if (index < 0 || index >= commandCount) {
      throw RangeError('command $index outside $commandCount');
    }
    final b = index * tableCommandWords;
    return TableCommand(
      tableKey: Key64(_commands[b], _commands[b + 1]),
      node: _commands[b + 2],
      op: _commands[b + 3],
      payloadOff: _commands[b + 4],
      payloadLen: _commands[b + 5],
    );
  }

  Uint8List commandPayload(int index) {
    if (index < 0 || index >= commandCount) {
      throw RangeError('command $index outside $commandCount');
    }
    final b = index * tableCommandWords;
    final off = _commands[b + 4];
    final len = _commands[b + 5];
    return Uint8List.sublistView(_commandBytes, off, off + len);
  }

  // ---- node rows -----------------------------------------------------------------------------

  int _packed(int index) => _rows[index * nodeRowWords + _packedWord];

  bool isLive(int index) => index > 0 && index < nodeCapacity && (_packed(index) >>> 24) & _flagLive != 0;
  bool isInline(int index) => isLive(index) && (_packed(index) >>> 24) & _flagInline != 0;

  /// Compact paragraph slot for live node [index], or `-1` when dead, unmapped, or owner-mismatched.
  int paragraphSlot(int index) {
    if (paragraphCount == 0 || !isLive(index) || index >= _nodeToParagraph.length) return -1;
    final slot = _nodeToParagraph[index];
    if (slot == paragraphNone || slot >= paragraphCount) return -1;
    return _paragraphs[slot * paragraphSpanWords] == nodeId(index) ? slot : -1;
  }

  /// Decoded span descriptor of compiled paragraph [slot].
  ParagraphSpan paragraphSpan(int slot) {
    if (slot < 0 || slot >= paragraphCount) {
      throw RangeError('paragraph $slot outside $paragraphCount');
    }
    final b = slot * paragraphSpanWords;
    final w6 = _paragraphs[b + 6];
    final w7 = _paragraphs[b + 7];
    return ParagraphSpan(
      ownerNodeId: _paragraphs[b],
      textOff: _paragraphs[b + 1],
      textLen: _paragraphs[b + 2],
      runOff: _paragraphs[b + 3],
      runLen: _paragraphs[b + 4],
      maxLines: _paragraphs[b + 5],
      textAlign: w6 & 0xFF,
      whiteSpace: (w6 >>> 8) & 0xFF,
      wordBreak: (w6 >>> 16) & 0xFF,
      overflowWrap: (w6 >>> 24) & 0xFF,
      baseDirection: w7 & 0xFF,
      flags: (w7 >>> 8) & 0xFF,
    );
  }

  /// Contiguous UTF-8 text of compiled paragraph [slot].
  String paragraphText(int slot) {
    if (slot < 0 || slot >= paragraphCount) {
      throw RangeError('paragraph $slot outside $paragraphCount');
    }
    final base = slot * paragraphSpanWords;
    final off = _paragraphs[base + 1];
    final len = _paragraphs[base + 2];
    final flags = (_paragraphs[base + 7] >>> 8) & 0xFF;
    if ((flags & paragraphFlagStoreTextSlab) != 0) {
      return text(off, len);
    }
    if (off < 0 || len < 0 || off > _paragraphText.length || len > _paragraphText.length - off) {
      throw RangeError('paragraphText [$off, +$len) outside ${_paragraphText.length}');
    }
    return len == 0 ? '' : decodeUtf8PreserveBom(Uint8List.sublistView(_paragraphText, off, off + len));
  }

  int paragraphRunOffset(int slot) {
    if (slot < 0 || slot >= paragraphCount) throw RangeError('paragraph $slot outside $paragraphCount');
    return _paragraphs[slot * paragraphSpanWords + 3];
  }

  int paragraphRunCountOf(int slot) {
    if (slot < 0 || slot >= paragraphCount) throw RangeError('paragraph $slot outside $paragraphCount');
    return _paragraphs[slot * paragraphSpanWords + 4];
  }

  /// Decoded styled run at global index [runIndex].
  TextRun runAt(int runIndex) {
    if (runIndex < 0 || runIndex >= paragraphRunCount) {
      throw RangeError('run $runIndex outside $paragraphRunCount');
    }
    final b = runIndex * textRunWords;
    final w10 = _paragraphRuns[b + 10];
    final w11 = _paragraphRuns[b + 11];
    return TextRun(
      textOff: _paragraphRuns[b],
      textLen: _paragraphRuns[b + 1],
      nodeId: _paragraphRuns[b + 2],
      color: _paragraphRuns[b + 3],
      background: _paragraphRuns[b + 4],
      fontSize: _paragraphRunsF[b + 5],
      letterSpacing: _paragraphRunsF[b + 6],
      lineHeight: _paragraphRunsF[b + 7],
      fontFamilyOff: _paragraphRuns[b + 8],
      fontFamilyLen: _paragraphRuns[b + 9],
      fontWeight: w10 & 0xFFFF,
      lineHeightUnit: (w10 >>> 16) & 0xFF,
      fontStyle: (w10 >>> 24) & 0xFF,
      textDecoration: w11 & 0xFF,
      verticalAlign: (w11 >>> 8) & 0xFF,
      runFlags: (w11 >>> 16) & 0xFF,
    );
  }

  /// Styled runs of paragraph [slot].
  List<TextRun> paragraphRuns(int slot) {
    final off = paragraphRunOffset(slot);
    final len = paragraphRunCountOf(slot);
    return List<TextRun>.generate(len, (i) => runAt(off + i), growable: false);
  }

  /// UTF-8 text of [run] within paragraph [slot].
  String runText(int slot, TextRun run) {
    if (slot < 0 || slot >= paragraphCount) throw RangeError('paragraph $slot outside $paragraphCount');
    final pb = slot * paragraphSpanWords;
    final off = _paragraphs[pb + 1] + run.textOff;
    final len = run.textLen;
    final flags = (_paragraphs[pb + 7] >>> 8) & 0xFF;
    if ((flags & paragraphFlagStoreTextSlab) != 0) return text(off, len);
    return len == 0 ? '' : decodeUtf8PreserveBom(Uint8List.sublistView(_paragraphText, off, off + len));
  }

  /// Font-family list of [run] from `textSlab` (empty for default UI font).
  String runFontFamily(TextRun run) => run.fontFamilyLen == 0 ? '' : text(run.fontFamilyOff, run.fontFamilyLen);

  int generation(int index) => _packed(index) & 0xFF;
  int primarySlot(int index) => (_packed(index) >>> 8) & 0xFF;
  int effects(int index) => (_packed(index) >>> 16) & 0xFF;
  int flags(int index) => _packed(index) >>> 24;

  /// Raw parent `NodeId` (`0` = root / detached).
  int parentId(int index) => _rows[index * nodeRowWords + _parentWord];

  /// `true` when table [slot] is attached to node [index].
  bool hasTable(int index, int slot) {
    if (slot < 0 || slot >= maxTableSlots || index <= 0 || index >= nodeCapacity) {
      return false;
    }
    return (_rows[index * nodeRowWords + (slot >>> 5)] >>> (slot & 31)) & 1 != 0;
  }

  /// Raw `NodeId` of live slot [index].
  int nodeId(int index) => (generation(index) << 24) | index;

  /// Slot index of raw [nodeId], or `-1` when it is null, stale, or dead.
  int indexOf(int nodeId) {
    final index = nodeId & nodeIndexMask;
    if (!isLive(index) || generation(index) != (nodeId >>> 24) & 0xFF) {
      return -1;
    }
    return index;
  }

  // ---- layout rects --------------------------------------------------------------------------

  double x(int index) => _rects[index * layoutRectFloats];
  double y(int index) => _rects[index * layoutRectFloats + 1];
  double width(int index) => _rects[index * layoutRectFloats + 2];
  double height(int index) => _rects[index * layoutRectFloats + 3];

  // ---- scroll offsets ------------------------------------------------------------------------

  /// Number of published scroll containers (a scrolled-back container may publish a zero shift).
  int get scrollCount => _scroll.length ~/ scrollOffsetWords;

  /// Visual child shift `(x, y)` of live node [index] (children paint and hit-test at
  /// `rect - shift`); `(0, 0)` when it is not scrolled. O(log scrollCount).
  (double, double) scrollShift(int index) {
    if (!isLive(index)) {
      return (0.0, 0.0);
    }
    final id = nodeId(index);
    var lo = 0;
    var hi = scrollCount;
    while (lo < hi) {
      final mid = (lo + hi) >>> 1;
      final at = _scroll[mid * scrollOffsetWords];
      if (at == id) {
        return (_scrollF[mid * scrollOffsetWords + 1], _scrollF[mid * scrollOffsetWords + 2]);
      }
      if (at < id) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return (0.0, 0.0);
  }

  // ---- children ------------------------------------------------------------------------------

  static final Uint32List _emptyU32 = Uint32List(0);

  /// Child count of live node [index] (zero-alloc; validates range against the children slab).
  int childCount(int index) {
    if (!isLive(index)) {
      return 0;
    }
    final off = _rows[index * nodeRowWords + _childOffWord];
    final len = _rows[index * nodeRowWords + _childLenWord];
    if (off > _children.length || len > _children.length - off) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'node $index children [$off, +$len) outside slab (${_children.length})');
    }
    return len;
  }

  /// Raw child `NodeId`s of [index] in paint order (zero-copy view). Empty for dead nodes; a child
  /// range outside the slab throws [SceneException] (checked here, on read, like C++
  /// `node_children`, so opening a frame never walks every row).
  Uint32List children(int index) {
    final len = childCount(index);
    if (len == 0) {
      return _emptyU32;
    }
    final off = _rows[index * nodeRowWords + _childOffWord];
    return Uint32List.sublistView(_children, off, off + len);
  }

  // ---- text ----------------------------------------------------------------------------------

  /// View of `textSlab[offset ..< offset + len]`; throws [RangeError] when out of range or not on
  /// UTF-8 boundaries.
  Uint8List textBytes(int offset, int len) {
    if (offset < 0 || len < 0 || offset > _text.length || len > _text.length - offset ||
        !_isBoundary(offset) || !_isBoundary(offset + len)) {
      throw RangeError('text [$offset, +$len) outside textSlab (${_text.length}) or splits a code point');
    }
    return Uint8List.sublistView(_text, offset, offset + len);
  }

  /// Text at `[offset, offset + len)`; a leading U+FEFF is kept (never stripped).
  String text(int offset, int len) => len == 0 ? '' : decodeUtf8PreserveBom(textBytes(offset, len));

  static bool _isBoundaryIn(Uint8List slab, int at) => at == slab.length || (slab[at] & 0xC0) != 0x80;

  bool _isBoundary(int at) => _isBoundaryIn(_text, at);

  // ---- tables --------------------------------------------------------------------------------

  /// Published table with [key], or `null` (O(tables)).
  TableReader? findTable(Key64 key) {
    for (final t in tables) {
      if (t.key == key) {
        return t;
      }
    }
    return null;
  }

  /// Published table bound to [slot], or `null`.
  TableReader? tableAtSlot(int slot) => slot >= 0 && slot < maxTableSlots ? _bySlot[slot] : null;

  /// Row of live node [index] in [table], or `-1` when the table is absent or not attached to it.
  ///
  /// O(1): dense rows are node indices, sparse rows resolve through the published row index and
  /// must be owned by the node's current `NodeId` (generation checked), so a freed or recycled
  /// slot with stale `table_set` bits never resolves.
  int rowOf(TableReader? table, int index) {
    if (table == null || !isLive(index) || !hasTable(index, table.slot)) {
      return -1;
    }
    return (table.isSparse ? table.rowOf(nodeId(index)) : table.rowOfNode(index)) ?? -1;
  }

  /// Text of `str` field [field] in [row] of [table].
  String str(TableReader table, int row, FieldSpec field) {
    final (offset, len) = table.str(row, field);
    return text(offset, len);
  }

  /// Nearest row (starting at live node [index]) in inherited [table] where [field] is explicitly
  /// set (`explicitMask` word 0), or `-1` when none sets it (caller falls back to table defaults).
  /// Non-inheriting fields inspect only [index]. Bounded by [nodeCapacity] against cyclic parents.
  int inheritedRowOf(TableReader? table, int index, FieldSpec field) {
    if (table == null) {
      return -1;
    }
    var cur = index;
    for (var depth = 0; cur > 0 && depth < nodeCapacity; depth++) {
      final r = rowOf(table, cur);
      if (r >= 0 && table.isExplicit(r, field)) {
        return r;
      }
      if (!field.inherits) {
        return -1;
      }
      final next = indexOf(parentId(cur));
      if (next <= 0 || next == cur) {
        return -1;
      }
      cur = next;
    }
    return -1;
  }
}

/// Content versions of published resources across observed frames, for host caches keyed by
/// resource content (decoded images): a version stays stable while the resource's bytes do and is
/// never reused, so a stale decode (or a failed one) never answers for new bytes.
///
/// Folds `scene_epoch` + per-frame `dirty_resources` in: a new epoch, or a frame gap (the
/// skipped frames' dirty lists are gone), drops every version; otherwise exactly the dirty ids.
/// Zero hashing: invalidation costs O(dirty ids) per frame.
final class ResourceVersions {
  /// Shared by every instance, so versions of different sessions / painters never collide in one
  /// shared cache.
  static int _next = 0;

  final Map<int, int> _versions = <int, int>{};
  int _epoch = -1;
  Key64? _frame;

  /// Folds in one published frame (repeat calls for the same frame are no-ops). [onRetired]
  /// receives every version this frame supersedes, so caches keyed by it evict at once.
  void observe(int sceneEpoch, Key64 frameId, Uint32List dirtyResources, {void Function(int version)? onRetired}) {
    final last = _frame;
    if (last == frameId && sceneEpoch == _epoch) {
      return;
    }
    if (sceneEpoch != _epoch || last == null || !_follows(frameId, last)) {
      if (onRetired != null) {
        _versions.values.forEach(onRetired);
      }
      _versions.clear();
    } else {
      for (final id in dirtyResources) {
        final retired = _versions.remove(id);
        if (retired != null) {
          onRetired?.call(retired);
        }
      }
    }
    _epoch = sceneEpoch;
    _frame = frameId;
  }

  /// Version of [resourceId]'s current bytes.
  int versionOf(int resourceId) => _versions[resourceId] ??= ++_next;

  static bool _follows(Key64 next, Key64 prev) {
    final lo = (prev.lo + 1) & 0xFFFFFFFF;
    return next.lo == lo && next.hi == (lo == 0 ? (prev.hi + 1) & 0xFFFFFFFF : prev.hi);
  }
}
