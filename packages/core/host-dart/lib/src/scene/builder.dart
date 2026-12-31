/// In-memory scene authoring: builds one validated [SceneReader] frame from nodes, word-table rows,
/// paragraphs, scroll offsets, overlays, and scene facts, without a runtime. Shared by previews,
/// showcase stages, and host tests (Flutter adds `Rect` / `NvSceneTree` conveniences on top).
library;

import 'dart:convert' show utf8;
import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart' show nvTopLayerStateHidden, nvTopLayerStateHoisted;
import '../generated/nv_tables.generated.dart';
import '../generated/scene_facts.generated.dart';
import 'field_write.dart';
import 'reader.dart';
import 'table_reader.dart';

/// Shape of one generated table (`*Table` constants).
final class TableShape {
  const TableShape(this.key, this.words, this.sparse, this.defaults);

  final Key64 key;
  final int words;
  final bool sparse;
  final List<int> defaults;
}

const visualShape = TableShape(VisualTable.key, VisualTable.words, !VisualTable.dense, VisualTable.defaults);
const layoutShape = TableShape(LayoutTable.key, LayoutTable.words, !LayoutTable.dense, LayoutTable.defaults);
const scrollShape = TableShape(ScrollTable.key, ScrollTable.words, !ScrollTable.dense, ScrollTable.defaults);
const textShape = TableShape(TextTable.key, TextTable.words, !TextTable.dense, TextTable.defaults);
const typographyShape =
    TableShape(TypographyTable.key, TypographyTable.words, !TypographyTable.dense, TypographyTable.defaults);
const interactionShape =
    TableShape(InteractionTable.key, InteractionTable.words, !InteractionTable.dense, InteractionTable.defaults);
const a11yShape = TableShape(
    AccessibilityTable.key, AccessibilityTable.words, !AccessibilityTable.dense, AccessibilityTable.defaults);
const transformShape =
    TableShape(TransformTable.key, TransformTable.words, !TransformTable.dense, TransformTable.defaults);
const overlayShape =
    TableShape(OverlayTable.key, OverlayTable.words, !OverlayTable.dense, OverlayTable.defaults);

final class _Table {
  _Table(this.shape, this.slot);

  final TableShape shape;
  final int slot;

  /// Node index → row words (dense tables are materialized for every node at build time).
  final Map<int, Uint32List> rows = <int, Uint32List>{};
}

/// Builds one in-memory published frame. Node indices start at 1 (root); generations are 0.
final class SceneBuilder {
  static const Key64 _schema = Key64(0x1234, 0x5678);

  /// `left, top, width, height` per node slot (slot 0 is the null sentinel).
  final List<double> _rects = <double>[0, 0, 0, 0];
  final List<int> _parents = <int>[0];
  final List<bool> _inline = <bool>[false];
  final List<List<int>> _children = <List<int>>[<int>[]];
  final Map<Key64, _Table> _tables = <Key64, _Table>{};
  final Map<Key64, int> _pinnedSlots = <Key64, int>{};
  final Map<int, int> _primarySlots = <int, int>{};
  final Map<int, int> _layoutDirections = <int, int>{};
  final BytesBuilder _text = BytesBuilder();
  final BytesBuilder _paragraphText = BytesBuilder();
  final Map<int, int> _nodeToPara = <int, int>{};
  final List<int> _paragraphs = <int>[];
  final List<int> _paragraphRuns = <int>[];
  final List<(int, double, double)> _scroll = <(int, double, double)>[];
  final List<int> _overlays = <int>[];

  /// Adds a node under [parent] (`0` = root) and returns its index (= raw `NodeId`).
  int addNode(double left, double top, double width, double height, {int parent = 0, bool inline = false}) {
    final index = _parents.length;
    _rects.addAll(<double>[left, top, width, height]);
    _parents.add(parent);
    _inline.add(inline);
    _children.add(<int>[]);
    if (parent != 0) {
      _children[parent].add(index);
    }
    return index;
  }

  /// Attaches a compiled multi-run paragraph to [ownerIndex] painting [text]; [fullText] makes it a
  /// `text-overflow` cut of that logical text.
  void paragraph(
    int ownerIndex,
    String text,
    List<({int textOff, int textLen, int nodeId, int color, int background, double fontSize, int fontWeight, int runFlags})> runs, {
    List<int>? runFontVariations,
    List<int>? runFontFeatures,
    List<int>? runFontFamilies,
    List<double>? runBaselineShifts,
    String? fullText,
  }) {
    final textOff = _paragraphText.length;
    final bytes = utf8.encode(text);
    _paragraphText.add(bytes);
    var fullOff = textOff, fullLen = bytes.length;
    if (fullText != null) {
      final full = utf8.encode(fullText);
      fullOff = _paragraphText.length;
      fullLen = full.length;
      _paragraphText.add(full);
    }
    final runOff = _paragraphRuns.length ~/ textRunWords;
    final tmp = Uint32List(textRunWords);
    final tmpF = Float32List.sublistView(tmp);
    for (var i = 0; i < runs.length; i++) {
      final r = runs[i];
      tmp.fillRange(0, textRunWords, 0);
      tmp[0] = r.textOff;
      tmp[1] = r.textLen;
      tmp[2] = r.nodeId;
      tmp[3] = r.color;
      tmp[4] = r.background;
      tmpF[5] = r.fontSize;
      tmp[10] = r.fontWeight & 0xFFFF;
      tmp[11] = (r.runFlags & 0xFF) << 8;
      if (runFontVariations != null && i < runFontVariations.length) {
        tmp[12] = runFontVariations[i];
      }
      if (runFontFeatures != null && i < runFontFeatures.length) {
        tmp[14] = runFontFeatures[i];
      }
      if (runBaselineShifts != null && i < runBaselineShifts.length) {
        tmpF[16] = runBaselineShifts[i];
      }
      if (runFontFamilies != null && i < runFontFamilies.length) {
        tmp[17] = runFontFamilies[i];
      }
      _paragraphRuns.addAll(tmp);
    }
    final slot = _paragraphs.length ~/ paragraphSpanWords;
    _nodeToPara[ownerIndex] = slot;
    _paragraphs.addAll(<int>[ownerIndex, textOff, bytes.length, runOff, runs.length, 0, 0, 0, fullOff, fullLen]);
    assert(_paragraphs.length % paragraphSpanWords == 0);
  }

  /// Reserves an explicit table [slot] (`0..127`) for [shape] before attaching rows.
  void pinSlot(TableShape shape, int slot) {
    _pinnedSlots[shape.key] = slot;
  }

  /// Sets `NvNodeRow.primary_slot` for [index] to [slot] (`0..127`, or `primarySlotNone`).
  void primarySlot(int index, int slot) {
    _primarySlots[index] = slot;
  }

  /// Sets the published `layout_direction` scene fact (`nvLayoutDirLtr` / `nvLayoutDirRtl`) for [index].
  void layoutDirection(int index, int dir) {
    _layoutDirections[index] = dir;
  }

  int _nextFreeSlot() {
    final used = <int>{for (final t in _tables.values) t.slot, ..._pinnedSlots.values};
    for (var slot = 0; slot < maxTableSlots; slot++) {
      if (!used.contains(slot)) {
        return slot;
      }
    }
    throw StateError('all $maxTableSlots table slots are occupied');
  }

  Uint32List _row(TableShape shape, int index) {
    final t = _tables.putIfAbsent(shape.key, () => _Table(shape, _pinnedSlots[shape.key] ?? _nextFreeSlot()));
    return t.rows.putIfAbsent(index, () => Uint32List.fromList(shape.defaults));
  }

  /// Writes raw field bits (attaching the table to [index]).
  void bits(TableShape shape, int index, FieldSpec f, int value) => f.write(_row(shape, index), value);

  /// Writes an optional field's encoded bits according to [f.opt] (`null` clears it).
  void optBits(TableShape shape, int index, FieldSpec f, int? value) => f.writeOpt(_row(shape, index), value);

  /// Writes a table's `EventSet` mask at [eventsWord] (attaching the table to [index]).
  void events(TableShape shape, int index, int eventsWord, int mask) {
    _row(shape, index)[eventsWord] = mask & 0xFFFFFFFF;
  }

  /// Writes the `__explicit` override bitmask (word 0) of an inherited table row for [fields].
  void explicit(TableShape shape, int index, Iterable<FieldSpec> fields) {
    var mask = 0;
    for (final f in fields) {
      assert(f.hasExplicitBit, 'field has no explicitBit');
      mask |= 1 << f.explicitBit;
    }
    _row(shape, index)[0] = mask & 0xFFFFFFFF;
  }

  void f32(TableShape shape, int index, FieldSpec f, double value) => f.writeF32(_row(shape, index), value);

  /// Writes a two-word signed 64-bit integer (`FieldKind.i64`) in little-endian word order.
  void i64(TableShape shape, int index, FieldSpec f, int value) => f.writeI64(_row(shape, index), value);

  /// `Length` (f32 bits with the unit tag in the low two bits: points or percent).
  void length(TableShape shape, int index, FieldSpec f, double value, {bool percent = false}) =>
      f.writeLength(_row(shape, index), value, percent: percent);

  /// Appends [value] to the text slab and points the `str` field [f] at it.
  void str(TableShape shape, int index, FieldSpec f, String value) {
    final bytes = utf8.encode(value);
    f.writeSpan(_row(shape, index), _text.length, bytes.length);
    _text.add(bytes);
  }

  /// Attaches [shape] to [index] and makes it the node's primary table (`NvNodeRow.primary_slot`).
  void primary(TableShape shape, int index) {
    _row(shape, index);
    _primarySlots[index] = _tables[shape.key]!.slot;
  }

  /// Attaches [shape] to [index] with its defaults only.
  void attach(TableShape shape, int index) {
    _row(shape, index);
    if (identical(shape, overlayShape)) {
      _overlayRoots.add(index);
    }
  }

  final List<int> _overlayRoots = <int>[];

  /// The runtime's `close_target` / `topmost_modal` scene facts (raw node ids, `0`: none); the
  /// builder publishes them as given, never derived from the overlay flags.
  int closeTarget = 0;
  int topmostModal = 0;

  /// The runtime's `box_kinds` scene fact by node slot (`nvBoxKindBox` when absent): hosts hide
  /// on it, never on the raw `layout.display` row.
  final Map<int, int> _boxKinds = <int, int>{};
  void boxKind(int index, int kind) => _boxKinds[index] = kind;
  Uint8List _boxKindsOf(int cap) {
    final kinds = Uint8List(cap);
    _boxKinds.forEach((index, kind) => kinds[index] = kind);
    return kinds;
  }

  /// The runtime's `focusable` scene fact by node slot: whether it takes the focus.
  final Set<int> _focusable = <int>{};
  void focusable(int index, [bool isFocusable = true]) => isFocusable ? _focusable.add(index) : _focusable.remove(index);
  Uint8List _focusableOf(int cap) {
    final facts = Uint8List(cap);
    for (final index in _focusable) {
      facts[index] = 1;
    }
    return facts;
  }

  void scrollOffset(int index, double x, double y) => _scroll.add((index, x, y));

  /// Appends an open `NvOverlayItem` for [index] at a viewport rect (published `HOISTED`), anchored
  /// to [anchor] (`0`: unanchored).
  void addOverlay(int index, double left, double top, double width, double height,
      {int flags = 0, int layer = 1, int backdropColor = 0x8C2A170F, int anchor = 0}) {
    _overlays.addAll(<int>[
      index,
      f32ToBits(left),
      f32ToBits(top),
      f32ToBits(width),
      f32ToBits(height),
      (flags & 0xFFFF) | ((layer & 0xFF) << 16),
      backdropColor,
      anchor,
    ]);
  }

  /// Corrupts the frame: [child] also appears in [parent]'s children slab (its own parent row is
  /// untouched), so a walk can loop.
  void extraChild(int parent, int child) => _children[parent].add(child);

  /// Corrupts the frame: [index]'s parent row points at [parent] (children slab untouched).
  void reparent(int index, int parent) => _parents[index] = parent;

  SceneReader build({Key64 frameId = const Key64(1, 0), int sceneEpoch = 0, List<int> dirtyResources = const []}) {
    final cap = _parents.length;
    final rows = Uint32List(cap * nodeRowWords);
    final rects = Float32List(cap * layoutRectFloats);
    final kids = <int>[];
    for (var i = 1; i < cap; i++) {
      final b = i * nodeRowWords;
      rows[b + 4] = _parents[i];
      rows[b + 5] = kids.length;
      rows[b + 6] = _children[i].length;
      final flags = 1 | (_inline[i] ? 2 : 0);
      final primary = _primarySlots[i] ?? primarySlotNone;
      rows[b + 7] = ((primary & 0xFF) << 8) | (flags << 24);
      kids.addAll(_children[i]);
      rects.setAll(i * layoutRectFloats, _rects.getRange(i * 4, i * 4 + 4));
    }
    final tables = <TableReader>[];
    for (final t in _tables.values) {
      final shape = t.shape;
      for (final i in t.rows.keys) {
        rows[i * nodeRowWords + (t.slot >>> 5)] |= 1 << (t.slot & 31);
      }
      final owners = shape.sparse ? (t.rows.keys.toList()..sort()) : null;
      final count = owners?.length ?? cap;
      final words = Uint32List(count * shape.words);
      for (var r = 0; r < count; r++) {
        final index = owners?[r] ?? r;
        words.setAll(r * shape.words, t.rows[index] ?? shape.defaults);
      }
      tables.add(owners == null
          ? TableReader(key: shape.key, slot: t.slot, words: shape.words, rowCount: count, rows: ByteData.sublistView(words))
          : TableReader.sparse(
              key: shape.key, slot: t.slot, words: shape.words, rows: ByteData.sublistView(words), owners: owners));
    }
    final scroll = Uint32List(_scroll.length * 3);
    final scrollF = Float32List.sublistView(scroll);
    final sorted = [..._scroll]..sort((a, b) => a.$1.compareTo(b.$1));
    for (var i = 0; i < sorted.length; i++) {
      scroll[i * 3] = sorted[i].$1;
      scrollF[i * 3 + 1] = sorted[i].$2;
      scrollF[i * 3 + 2] = sorted[i].$3;
    }
    Uint32List? n2p;
    if (_paragraphs.isNotEmpty) {
      n2p = Uint32List(cap)..fillRange(0, cap, paragraphNone);
      _nodeToPara.forEach((idx, slot) => n2p![idx] = slot);
    }
    return SceneReader(
      expectedSchema: _schema,
      schemaHash: _schema,
      frameId: frameId,
      sceneEpoch: sceneEpoch,
      dirtyResources: Uint32List.fromList(dirtyResources),
      nodeCapacity: cap,
      rows: rows,
      rects: rects,
      textSlab: _text.toBytes(),
      childrenSlab: Uint32List.fromList(kids),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: tables,
      scrollOffsets: scroll,
      nodeToParagraph: n2p,
      paragraphs: _paragraphs.isEmpty ? null : Uint32List.fromList(_paragraphs),
      paragraphRuns: _paragraphRuns.isEmpty ? null : Uint32List.fromList(_paragraphRuns),
      paragraphText: _paragraphs.isEmpty ? null : _paragraphText.toBytes(),
      overlays: _overlays.isEmpty ? null : Uint32List.fromList(_overlays),
      facts: sceneFactEntries(
          topLayerStates: _topLayerStates(cap),
          boxKinds: _boxKindsOf(cap),
          focusable: _focusableOf(cap),
          layoutDirection: _layoutDirectionsOf(cap),
          closeTarget: closeTarget,
          topmostModal: topmostModal),
    );
  }

  /// Like the runtime: every overlay item's slot `HOISTED`, every other `Overlay` root `HIDDEN`
  /// (closed: alive but omitted), everything else `NONE`.
  Uint8List _topLayerStates(int cap) {
    final states = Uint8List(cap);
    for (final root in _overlayRoots) {
      states[root] = nvTopLayerStateHidden;
    }
    for (var i = 0; i < _overlays.length; i += overlayItemWords) {
      states[_overlays[i] & nodeIndexMask] = nvTopLayerStateHoisted;
    }
    return states;
  }

  Uint8List _layoutDirectionsOf(int cap) {
    final dirs = Uint8List(cap);
    _layoutDirections.forEach((index, dir) {
      if (index >= 0 && index < cap) {
        dirs[index] = dir;
      }
    });
    return dirs;
  }
}
