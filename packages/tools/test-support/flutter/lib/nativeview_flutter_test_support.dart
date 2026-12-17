/// Shared dev-only test helpers for Flutter backend, module, and pack tests: a synthetic
/// [SceneReader] builder (`SceneBuilder`, `TableShape`), in-memory [InMemorySceneResources],
/// and rasterization / PNG helpers (`rasterize`, `pixelAt`, `packRgba`, `makeSolidPngBytes`).
library;

import 'dart:convert';
import 'dart:ffi' as ffi;
import 'dart:io' show ZLibCodec;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Shape of one generated table (`*Table` constants).
final class TableShape {
  const TableShape(this.key, this.words, this.sparse, this.defaults);

  final Key64 key;
  final int words;
  final bool sparse;
  final List<int> defaults;
}

final visualShape = TableShape(VisualTable.key, VisualTable.words, !VisualTable.dense, VisualTable.defaults);
final layoutShape = TableShape(LayoutTable.key, LayoutTable.words, !LayoutTable.dense, LayoutTable.defaults);
final scrollShape = TableShape(ScrollTable.key, ScrollTable.words, !ScrollTable.dense, ScrollTable.defaults);
final textShape = TableShape(TextTable.key, TextTable.words, !TextTable.dense, TextTable.defaults);
final typographyShape =
    TableShape(TypographyTable.key, TypographyTable.words, !TypographyTable.dense, TypographyTable.defaults);
final interactionShape =
    TableShape(InteractionTable.key, InteractionTable.words, !InteractionTable.dense, InteractionTable.defaults);
final a11yShape = TableShape(
    AccessibilityTable.key, AccessibilityTable.words, !AccessibilityTable.dense, AccessibilityTable.defaults);
final transformShape =
    TableShape(TransformTable.key, TransformTable.words, !TransformTable.dense, TransformTable.defaults);
final overlayShape =
    TableShape(OverlayTable.key, OverlayTable.words, !OverlayTable.dense, OverlayTable.defaults);

/// Simple in-memory [NvSceneResources] keyed by resource id with strict kind checking.
final class InMemorySceneResources implements NvSceneResources {
  InMemorySceneResources(this.map);

  final Map<int, (Key64, Uint8List)> map;

  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = map[resourceId];
    return entry != null && entry.$1 == expectedKind ? entry.$2 : null;
  }
}

/// Reusable synthetic [NvCanvasController] for Flutter overlay and painter widget tests.
final class FakeNvCanvasController extends ChangeNotifier implements NvCanvasController {
  FakeNvCanvasController(this._scene);

  SceneReader _scene;
  final Map<int, (Key64, Uint8List)> payloads = <int, (Key64, Uint8List)>{};
  late final InMemorySceneResources _resources = InMemorySceneResources(payloads);
  final List<RuntimeEvent> dispatched = <RuntimeEvent>[];
  final ValueNotifier<int> _closeTarget = ValueNotifier<int>(0);
  final ValueNotifier<int> _focused = ValueNotifier<int>(0);
  bool _disposed = false;
  int _frameCount = 0;

  void publish(SceneReader next) {
    _scene = next;
    _frameCount++;
    notifyListeners();
  }

  @override
  RuntimeSession get session =>
      throw UnimplementedError('FakeNvCanvasController has no native RuntimeSession');
  @override
  ValueChanged<RuntimeEvent>? onEvent;
  @override
  ValueChanged<RuntimeEvent>? onAppEvent;
  @override
  Exception? lastError;
  @override
  int get lastTickDemand => nvTickDemandIdle;
  @override
  bool get hasDeferredTickTimer => false;
  @override
  double get lastFrameDelta => 0;
  @override
  int get frameCount => _frameCount;
  @override
  bool get isDisposed => _disposed;
  @override
  bool get isAbsorbingFrame => false;
  @override
  bool get isPairConnected => false;
  @override
  bool get dispatchIsSynchronous => true;
  @override
  ValueListenable<int> get closeRequestTarget => _closeTarget;
  @override
  ValueListenable<int> get focusedNode => _focused;
  @override
  int get focusedNodeId => _focused.value;
  @override
  String? get defaultFontFamily => null;
  @override
  int get cachedParagraphCount => 0;
  @override
  NvSceneResources get resources => _resources;
  @override
  void attachApp(ffi.DynamicLibrary app, {String symbol = 'nv_get_interface'}) {}
  @override
  void detachApp() {}
  @override
  void pair(String uri, {String token = ''}) {}
  @override
  void unpair() {}
  @override
  void submitFrame(Uint8List nv02) {}
  @override
  bool setProps(Map<String, Object?> props) => false;
  @override
  void restoreState(Uint8List state) {}
  @override
  bool applyHotPatch(Uint8List patch) => false;
  @override
  void sendCommand(String name, [Map<String, Object?> args = const <String, Object?>{}]) {}
  @override
  T withTree<T>(T Function(NvSceneTree tree) read) => read(NvSceneTree(_scene, resources: _resources));
  @override
  void dispatch(List<RuntimeEvent> events) {
    dispatched.addAll(events);
    final listener = onEvent;
    if (listener != null) {
      events.forEach(listener);
    }
  }
  @override
  int dispatchPointer(RuntimeEvent sample) {
    dispatched.add(sample);
    onEvent?.call(sample);
    return 0;
  }
  @override
  bool dispatchWheel(int nodeId, Offset delta, {int timestampUs = 0}) => false;
  @override
  void reportFocus(int nodeId, {required bool focused}) {}
  @override
  void setViewport(Size size, double devicePixelRatio) {}
  @override
  void setGestureSettings({required double touchSlop}) {}
  @override
  void setReducedMotion(bool reduced) {}
  @override
  int? pressHit(Offset point) => 0;
  @override
  void focusOnPress(int hit) {}
  @override
  int? scrollableAt(Offset point) => null;
  @override
  bool isBlockedByModalBackdrop(Offset point) => false;
  @override
  bool forwardCloseKey(String key, {String code = '', required bool down, bool repeat = false}) => false;
  @override
  bool forwardCloseKeyPress(String key, {String code = ''}) => false;
  @override
  bool forwardKey(String key, String code, {required bool down, int modifiers = 0, bool composing = false, int keyCode = 0}) => false;
  @override
  bool traverseFocus({
    required bool reverse,
    int flags = nvFocusTraverseNoWrap | nvFocusTraverseScrollIntoView,
  }) =>
      false;
  @override
  void applyTickDemand(int demand, int nextTickMs) {}
  @override
  void scheduleTick() {}
  @override
  MemoryTrimReport? notifyMemoryPressure(NvMemoryPressureLevel level) => null;
  @override
  bool tick([double dtSeconds = 0]) => false;
  @override
  void dispose() {
    _disposed = true;
    _closeTarget.dispose();
    _focused.dispose();
    super.dispose();
  }
}

final class _Table {
  _Table(this.shape, this.slot);

  final TableShape shape;
  final int slot;

  /// Node index → row words (dense tables are materialized for every node at build time).
  final Map<int, Uint32List> rows = <int, Uint32List>{};
}

/// Builds one synthetic published frame. Node indices start at 1 (root); generations are 0.
final class SceneBuilder {
  static const Key64 _schema = Key64(0x1234, 0x5678);

  final List<Rect> _rects = <Rect>[Rect.zero];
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
  int node(Rect rect, {int parent = 0, bool inline = false}) {
    final index = _rects.length;
    _rects.add(rect);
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
  void bits(TableShape shape, int index, FieldSpec f, int value) {
    final row = _row(shape, index);
    final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
    row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
  }

  /// Writes an optional field's encoded bits according to [f.opt] (`null` clears it).
  void optBits(TableShape shape, int index, FieldSpec f, int? value) {
    switch (f.opt) {
      case OptEncoding.required:
      case OptEncoding.zeroNiche:
        bits(shape, index, f, value ?? 0);
      case OptEncoding.bit0Present:
        bits(shape, index, f, value == null ? 0 : ((value << 1) | 1));
      case OptEncoding.plusOne:
        bits(shape, index, f, value == null ? 0 : value + 1);
      case OptEncoding.wideBit:
        if (value == null) {
          bits(shape, index, f, 0);
        } else {
          bits(shape, index, f, 1);
          _row(shape, index)[f.valWord] = value & 0xFFFFFFFF;
        }
      case OptEncoding.tagXor:
        throw UnsupportedError('use length/gridLine helper for tagXor fields');
    }
  }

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

  void f32(TableShape shape, int index, FieldSpec f, double value) =>
      bits(shape, index, f, (ByteData(4)..setFloat32(0, value, Endian.little)).getUint32(0, Endian.little));

  /// Writes a two-word signed 64-bit integer (`FieldKind.i64`) in little-endian word order.
  void i64(TableShape shape, int index, FieldSpec f, int value) {
    final b = Key64.fromInt(value);
    final row = _row(shape, index);
    row[f.word] = b.lo;
    row[f.word + 1] = b.hi;
  }

  /// `Length` (f32 bits with the unit tag in the low two bits: `0` points, `1` percent).
  void length(TableShape shape, int index, FieldSpec f, double value, {bool percent = false}) => bits(shape, index, f,
      ((ByteData(4)..setFloat32(0, value, Endian.little)).getUint32(0, Endian.little) & ~3) | (percent ? 1 : 0));

  void str(TableShape shape, int index, FieldSpec f, String value) {
    final bytes = utf8.encode(value);
    final row = _row(shape, index);
    row[f.word] = _text.length;
    row[f.word + 1] = bytes.length;
    _text.add(bytes);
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

  void scrollOffset(int index, double x, double y) => _scroll.add((index, x, y));

  /// Appends an open `NvOverlayItem` for [index] at viewport [rect] (published `HOISTED`), anchored
  /// to [anchor] (`0`: unanchored).
  void overlay(int index, Rect rect, {int flags = 0, int layer = 1, int backdropColor = 0x8C2A170F, int anchor = 0}) {
    final bd = ByteData(16)
      ..setFloat32(0, rect.left, Endian.little)
      ..setFloat32(4, rect.top, Endian.little)
      ..setFloat32(8, rect.width, Endian.little)
      ..setFloat32(12, rect.height, Endian.little);
    _overlays.addAll(<int>[
      index,
      bd.getUint32(0, Endian.little),
      bd.getUint32(4, Endian.little),
      bd.getUint32(8, Endian.little),
      bd.getUint32(12, Endian.little),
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
    final cap = _rects.length;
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
      final r = _rects[i];
      rects.setAll(i * layoutRectFloats, [r.left, r.top, r.width, r.height]);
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

  NvSceneTree tree({Key64 frameId = const Key64(1, 0), int sceneEpoch = 0, List<int> dirtyResources = const []}) =>
      NvSceneTree(build(frameId: frameId, sceneEpoch: sceneEpoch, dirtyResources: dirtyResources));
}

/// Packed `r | g << 8 | b << 16 | a << 24`.
int packRgba(int r, int g, int b, [int a = 255]) => r | (g << 8) | (b << 16) | (a << 24);

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

/// Rasterizes composited [PaintingContext] output (including [BackdropFilterLayer],
/// [ClipRRectLayer], [OpacityLayer], and [PictureLayer]s) into a `width × height` RGBA buffer.
Future<Uint8List> rasterizeWithContext(
  int width,
  int height,
  void Function(PaintingContext context) draw,
) async {
  final bounds = Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble());
  final root = OffsetLayer();
  final pc = _TestPaintingContext(root, bounds);
  try {
    draw(pc);
    pc.finish();
    final img = await root.toImage(bounds);
    try {
      final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      return bytes!.buffer.asUint8List();
    } finally {
      img.dispose();
    }
  } finally {
    root.dispose();
  }
}

/// Rasterizes [draw] into a `width × height` RGBA buffer.
Future<Uint8List> rasterize(int width, int height, void Function(Canvas canvas) draw) async {
  final recorder = ui.PictureRecorder();
  draw(Canvas(recorder, Rect.fromLTWH(0, 0, width.toDouble(), height.toDouble())));
  final picture = recorder.endRecording();
  final img = await picture.toImage(width, height);
  final bytes = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
  img.dispose();
  picture.dispose();
  return bytes!.buffer.asUint8List();
}

(int, int, int, int) pixelAt(Uint8List rgba, int width, int x, int y) {
  final off = (y * width + x) * 4;
  return (rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
}

/// Solid-color uncompressed PNG (`zlib`-wrapped stored IDAT) of `width × height`.
Uint8List makeSolidPngBytes(int r, int g, int b, {int width = 2, int height = 2}) {
  final raw = BytesBuilder(copy: false);
  for (var y = 0; y < height; y++) {
    raw.addByte(0); // filter type None
    for (var x = 0; x < width; x++) {
      raw.addByte(r & 0xFF);
      raw.addByte(g & 0xFF);
      raw.addByte(b & 0xFF);
      raw.addByte(255);
    }
  }
  final idatPayload = Uint8List.fromList(ZLibCodec(level: 0).encode(raw.toBytes()));

  int crc32(List<int> tag, List<int> data) {
    var crc = 0xFFFFFFFF;
    for (final byte in <int>[...tag, ...data]) {
      crc ^= byte & 0xFF;
      for (var k = 0; k < 8; k++) {
        crc = (crc & 1) != 0 ? (0xEDB88320 ^ (crc >>> 1)) : (crc >>> 1);
      }
    }
    return (~crc) & 0xFFFFFFFF;
  }

  final out = BytesBuilder(copy: false);
  out.add(<int>[137, 80, 78, 71, 13, 10, 26, 10]);

  void writeChunk(String name, Uint8List payload) {
    final tag = ascii.encode(name);
    final lenBd = ByteData(4)..setUint32(0, payload.length, Endian.big);
    out.add(lenBd.buffer.asUint8List());
    out.add(tag);
    out.add(payload);
    final crcBd = ByteData(4)..setUint32(0, crc32(tag, payload), Endian.big);
    out.add(crcBd.buffer.asUint8List());
  }

  final ihdr = ByteData(13)
    ..setUint32(0, width, Endian.big)
    ..setUint32(4, height, Endian.big)
    ..setUint8(8, 8) // 8-bit depth
    ..setUint8(9, 6) // RGBA
    ..setUint8(10, 0)
    ..setUint8(11, 0)
    ..setUint8(12, 0);
  writeChunk('IHDR', ihdr.buffer.asUint8List());
  writeChunk('IDAT', idatPayload);
  writeChunk('IEND', Uint8List(0));
  return out.toBytes();
}
