import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';
import 'table_scene_suite.dart' show expectScene;

const Key64 _schema = Key64(0x54181C0E, 0x9CA6E2D1);

/// Slot of the dense `nv.visual` and sparse `nv.text` tables in the synthetic frame.
const int _visualSlot = 3;
const int _textSlot = 37; // second table_set word: proves the 128-bit bitset indexing

/// Synthetic 4-slot frame: 0 = null, 1 = root (gen 0) with children [2, 3], 2 = text leaf (gen 5),
/// 3 = container (gen 1), with node 3 dead (not live) to prove liveness checks.
final class _Frame {
  _Frame() {
    void row(int i, {required int gen, required int flags, int parent = 0, int off = 0, int len = 0, List<int> slots = const []}) {
      final b = i * nodeRowWords;
      for (final s in slots) {
        rows[b + (s >> 5)] |= 1 << (s & 31);
      }
      rows[b + 4] = parent;
      rows[b + 5] = off;
      rows[b + 6] = len;
      rows[b + 7] = gen | (0xFF << 8) | (flags << 24);
    }

    row(1, gen: 0, flags: 1, off: 0, len: 2, slots: [_visualSlot]);
    row(2, gen: 5, flags: 1, parent: 1, slots: [_visualSlot, _textSlot]);
    row(3, gen: 1, flags: 0, parent: 1);
    rects.setAll(4, [0, 0, 320, 200, 8, 16, 100.5, 20]);
  }

  final rows = Uint32List(4 * nodeRowWords);
  final rects = Float32List(4 * layoutRectFloats);
  final text = Uint8List.fromList([0x68, 0xC3, 0xA9, 0x6C, 0x6C, 0x6F]); // "héllo"
  final children = Uint32List.fromList([2 | (5 << 24), 3 | (1 << 24)]);
  final dirty = Uint32List.fromList([1, 2]);
  final removed = Uint32List.fromList([9 | (2 << 24)]);

  TableReader visual() {
    final words = Uint32List(4 * VisualTable.words);
    words[2 * VisualTable.words + VisualTable.background.word] = 0xFF2010F0;
    return TableReader(
      key: VisualTable.key,
      slot: _visualSlot,
      words: VisualTable.words,
      rowCount: 4,
      rows: ByteData.sublistView(words),
    );
  }

  TableReader textTable() => TableReader.sparse(
        key: TextTable.key,
        slot: _textSlot,
        words: TextTable.words,
        rows: ByteData.sublistView(Uint32List(TextTable.words)..[1] = 6),
        owners: [2 | (5 << 24)],
      );

  SceneReader open({
    Key64 schema = _schema,
    int? capacity,
    Uint32List? rows,
    Float32List? rects,
    Uint8List? text,
    Uint32List? children,
    Uint32List? dirty,
    List<TableReader>? tables,
    Uint32List? scroll,
    Uint32List? dirtyResources,
    Uint32List? nodeToParagraph,
    Uint32List? paragraphs,
    Uint32List? paragraphRuns,
    Uint8List? paragraphText,
    Uint32List? overlays,
    List<SceneFactEntry>? facts,
  }) =>
      SceneReader(
        expectedSchema: _schema,
        schemaHash: schema,
        frameId: const Key64(7, 0xFFFF0000),
        nodeCapacity: capacity ?? 4,
        rows: rows ?? this.rows,
        rects: rects ?? this.rects,
        textSlab: text ?? this.text,
        childrenSlab: children ?? this.children,
        dirtyIndices: dirty ?? this.dirty,
        removedIds: removed,
        tables: tables ?? [visual(), textTable()],
        scrollOffsets: scroll,
        dirtyResources: dirtyResources,
        nodeToParagraph: nodeToParagraph,
        paragraphs: paragraphs,
        paragraphRuns: paragraphRuns,
        paragraphText: paragraphText,
        overlays: overlays,
        // A hostile capacity (-1) fails on the rows before the facts: any table will do.
        facts: facts ?? sceneFactEntries(topLayerStates: Uint8List(math.max(capacity ?? 4, 0)), boxKinds: Uint8List(math.max(capacity ?? 4, 0))),
      );
}

/// `NvScrollOffset[]` words for `(nodeId, x, y)` entries.
Uint32List _scrollSlab(List<(int, double, double)> entries) {
  final words = Uint32List(entries.length * scrollOffsetWords);
  final floats = Float32List.sublistView(words);
  for (var i = 0; i < entries.length; i++) {
    final (id, x, y) = entries[i];
    words[i * 3] = id;
    floats[i * 3 + 1] = x;
    floats[i * 3 + 2] = y;
  }
  return words;
}

void _runScrollOffsets(Check c, _Frame f) {
  final base = f.open();
  c.eq(base.scrollCount, 0, 'no scroll slab = nothing scrolled');
  c.eq(base.scrollShift(2), (0.0, 0.0), 'unscrolled shift is zero');
  final id1 = base.nodeId(1), id2 = base.nodeId(2);
  final s = f.open(scroll: _scrollSlab([(id1, 0, 12.5), (id2, 3, 40)]));
  c.eq(s.scrollCount, 2, 'scroll count');
  c.eq(s.scrollShift(1), (0.0, 12.5), 'first entry');
  c.eq(s.scrollShift(2), (3.0, 40.0), 'last entry (binary search)');
  c.eq(s.scrollShift(3), (0.0, 0.0), 'unlisted node');
  c.eq(s.scrollShift(0), (0.0, 0.0), 'null slot');
  final stale = f.open(scroll: _scrollSlab([((id2 & nodeIndexMask) | (((id2 >>> 24) + 1 & 0xFF) << 24), 0, 9)]));
  c.eq(stale.scrollShift(2), (0.0, 0.0), 'stale generation never matches');
  for (final (what, bad) in [
    ('ragged slab', Uint32List(4)),
    ('descending ids', _scrollSlab([(id2, 0, 1), (id1, 0, 1)])),
    ('duplicate ids', _scrollSlab([(id1, 0, 1), (id1, 0, 2)])),
    ('null node id', _scrollSlab([(0, 0, 1)])),
  ]) {
    c.throwsA<SceneException>(() => f.open(scroll: bad), 'rejects $what');
  }
}

/// `ResourceVersions`: stable while bytes are, bumped exactly for dirty ids, reset on a new epoch
/// or a frame gap (including the `u32` carry of the 64-bit frame id), never reused.
void _runResourceVersions(Check c) {
  final v = ResourceVersions();
  Uint32List ids(List<int> l) => Uint32List.fromList(l);
  v.observe(0, const Key64(1, 0), ids([]));
  final a = v.versionOf(7), b = v.versionOf(9);
  c.that(a != b, 'distinct ids, distinct versions');
  v.observe(0, const Key64(1, 0), ids([7]));
  c.eq(v.versionOf(7), a, 'repeat observe of one frame is a no-op');
  v.observe(0, const Key64(2, 0), ids([7]));
  final a2 = v.versionOf(7);
  c.that(a2 != a && v.versionOf(9) == b, 'dirty id re-versioned, clean id kept');
  v.observe(0, const Key64(4, 0), ids([]));
  final b3 = v.versionOf(9);
  c.that(b3 != b && v.versionOf(7) != a2, 'frame gap drops every version');
  v.observe(1, const Key64(5, 0), ids([]));
  c.that(v.versionOf(9) != b3, 'new scene epoch drops every version');
  v.observe(1, const Key64(0xFFFFFFFF, 3), ids([]));
  final carried = v.versionOf(9);
  v.observe(1, const Key64(0, 4), ids([]));
  c.eq(v.versionOf(9), carried, 'consecutive across the lo -> hi carry');
  final other = ResourceVersions()..observe(0, const Key64(1, 0), ids([]));
  c.that(other.versionOf(7) > carried, 'versions are never reused across instances');
  // `onRetired` reports exactly the superseded versions (dirty ids; everything on a reset).
  final retired = <int>[];
  final r = ResourceVersions()..observe(0, const Key64(1, 0), ids([]));
  final r7 = r.versionOf(7), r9 = r.versionOf(9);
  r.observe(0, const Key64(2, 0), ids([7, 8]), onRetired: retired.add);
  c.eq(retired.join(','), '$r7', 'dirty id retires its version; unversioned id 8 retires nothing');
  retired.clear();
  final r7b = r.versionOf(7);
  r.observe(1, const Key64(3, 0), ids([]), onRetired: retired.add);
  c.eq((retired..sort()).join(','), ([r7b, r9]..sort()).join(','), 'new epoch retires every version');
}

void _runParagraphs(Check c, _Frame f) {
  final owner2 = 2 | (5 << 24);
  final paraText = Uint8List.fromList([0x68, 0xC3, 0xA9, 0x20, 0x62, 0x6F, 0x6C, 0x64]); // "hé bold" (8 B)
  final fontText = Uint8List.fromList([0x49, 0x6E, 0x74, 0x65, 0x72, 0x2C, 0x68, 0xC3, 0xA9]); // "Inter,hé"
  final n2p = Uint32List.fromList([paragraphNone, paragraphNone, 0, paragraphNone]);
  final spans = Uint32List(paragraphSpanWords)
    ..[0] = owner2
    ..[1] = 0
    ..[2] = paraText.length
    ..[3] = 0
    ..[4] = 2
    ..[5] = 3
    ..[8] = 0
    ..[9] = paraText.length;
  final runs = Uint32List(2 * textRunWords);
  final runsF = Float32List.sublistView(runs);
  // run 0: "hé" (0..3), fontFamily "Inter" (0..5), 16pt, weight 400
  runs[0] = 0; runs[1] = 3; runs[2] = owner2; runs[3] = 0xFF112233;
  runsF[5] = 16.0; runs[8] = 0; runs[9] = 5; runs[10] = 400;
  // run 1: " bold" (3..8), 20pt, weight 700, italic, underline
  runs[textRunWords + 0] = 3; runs[textRunWords + 1] = 5; runs[textRunWords + 2] = owner2; runs[textRunWords + 3] = 0xFF0000FF;
  runsF[textRunWords + 5] = 20.0; runs[textRunWords + 10] = 700 | (1 << 24); runs[textRunWords + 11] = 1;

  final s = f.open(text: fontText, nodeToParagraph: n2p, paragraphs: spans, paragraphRuns: runs, paragraphText: paraText);
  c.eq(s.paragraphSlot(2), 0, 'paragraph slot');
  c.eq(s.paragraphSlot(1), -1, 'non-paragraph root');
  c.eq(s.paragraphSlot(3), -1, 'dead node has no paragraph');
  c.eq(s.paragraphText(0), 'hé bold', 'multi-run paragraph text');
  final sp = s.paragraphSpan(0);
  c.eq(sp.maxLines, 3, 'paragraph maxLines');
  final rs = s.paragraphRuns(0);
  c.eq(rs.length, 2, 'run count');
  c.eq(s.runText(0, rs[0]), 'hé', 'run 0 text');
  c.eq(s.runFontFamily(rs[0]), 'Inter', 'run 0 fontFamily');
  c.eq(s.runText(0, rs[1]), ' bold', 'run 1 text');
  c.that(rs[1].fontSize == 20.0 && rs[1].fontWeight == 700 && rs[1].fontStyle == 1 && rs[1].textDecoration == 1, 'run 1 style');
  c.that(!sp.truncated && !s.paragraphTruncated(0) && s.paragraphFullText(0) == 'hé bold', 'uncut: full = painted');

  // A `text-overflow` cut: "hé…" painted (6 B), logical "hé bold" right after it in the same slab.
  final cutText = Uint8List.fromList([0x68, 0xC3, 0xA9, 0xE2, 0x80, 0xA6, ...paraText]);
  final cutSpans = Uint32List.fromList(spans)..[2] = 6..[4] = 1..[8] = 6..[9] = paraText.length;
  final cutRuns = Uint32List.fromList(runs.sublist(0, textRunWords))..[1] = 6;
  final cut = f.open(text: fontText, nodeToParagraph: n2p, paragraphs: cutSpans, paragraphRuns: cutRuns, paragraphText: cutText);
  c.eq(cut.paragraphText(0), 'hé\u2026', 'painted cut text');
  c.eq(cut.paragraphFullText(0), 'hé bold', 'logical text');
  c.that(cut.paragraphTruncated(0) && cut.paragraphSpan(0).truncated, 'cut is truncated');
  c.eq(cut.runText(0, cut.paragraphRuns(0).single), 'hé\u2026', 'runs slice the painted text');
  // A single-run paragraph in the store text slab: its logical text shares that slab.
  final storeSpans = Uint32List.fromList(spans)
    ..[1] = 6..[2] = 3..[4] = 1..[7] = paragraphFlagStoreTextSlab << 8..[8] = 0..[9] = 9;
  final storeRuns = Uint32List.fromList(runs.sublist(0, textRunWords))..[1] = 3;
  final store = f.open(text: fontText, nodeToParagraph: n2p, paragraphs: storeSpans, paragraphRuns: storeRuns, paragraphText: paraText);
  c.eq(store.paragraphText(0), 'hé', 'store-slab painted text');
  c.eq(store.paragraphFullText(0), 'Inter,hé', 'store-slab logical text');
  // The logical range is validated like the painted one.
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: Uint32List.fromList(cutSpans)..[9] = 99,
          paragraphRuns: cutRuns, paragraphText: cutText), 'oob full text');
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: Uint32List.fromList(cutSpans)..[9] = 2,
          paragraphRuns: cutRuns, paragraphText: cutText), 'mid-utf8 full text end');

  // Owner mismatch yields -1.
  final wrongOwner = Uint32List.fromList(spans)..[0] = 2 | (6 << 24);
  c.eq(f.open(text: fontText, nodeToParagraph: n2p, paragraphs: wrongOwner, paragraphRuns: runs, paragraphText: paraText).paragraphSlot(2),
      -1, 'owner mismatch yields -1');

  // Malformed paragraph slabs rejected at construction.
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: Uint32List.fromList([paragraphNone, paragraphNone, 1, paragraphNone]),
          paragraphs: spans, paragraphRuns: runs, paragraphText: paraText), 'oob nodeToParagraph');
  final splitRun = Uint32List.fromList(runs)..[1] = 2..[textRunWords] = 2..[textRunWords + 1] = 6;
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: spans, paragraphRuns: splitRun, paragraphText: paraText),
      'mid-utf8 run split');
  final gapRun = Uint32List.fromList(runs)..[textRunWords] = 4..[textRunWords + 1] = 4;
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: spans, paragraphRuns: gapRun, paragraphText: paraText),
      'gapped run');
  final badFf = Uint32List.fromList(runs)..[8] = 8..[9] = 1;
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: spans, paragraphRuns: badFf, paragraphText: paraText),
      'mid-utf8 fontFamily');
  final emptyWithRuns = Uint32List.fromList(spans)..[2] = 0;
  expectScene(c, SceneErrorKind.invalidParagraph,
      () => f.open(text: fontText, nodeToParagraph: n2p, paragraphs: emptyWithRuns, paragraphRuns: runs, paragraphText: paraText),
      'empty text with non-empty runs');
}

void runRuntimeScene(Check c) {
  final f = _Frame();
  _runScrollOffsets(c, f);
  _runResourceVersions(c);
  _runParagraphs(c, f);
  final s = f.open();

  c.eq(s.frameId, const Key64(7, 0xFFFF0000), 'frameId exact above 2^53');
  c.eq(s.nodeCapacity, 4, 'capacity');
  c.that(!s.isLive(0), 'slot 0 (null) never live');
  c.that(s.isLive(1) && s.isLive(2) && !s.isLive(3), 'liveness from flags');
  c.that(!s.isLive(4) && !s.isLive(-1), 'out-of-range slots are not live');
  c.eq(s.generation(2), 5, 'generation');
  c.eq(s.primarySlot(1), primarySlotNone, 'primary slot');
  c.eq(s.parentId(2), 1, 'parent');
  c.eq(s.nodeId(2), 2 | (5 << 24), 'nodeId packs generation');
  c.eq(s.indexOf(2 | (5 << 24)), 2, 'indexOf live id');
  c.eq(s.indexOf(2 | (4 << 24)), -1, 'stale generation rejected');
  c.eq(s.indexOf(3 | (1 << 24)), -1, 'dead slot rejected');
  c.eq(s.indexOf(0), -1, 'null id rejected');
  c.that(s.hasTable(2, _textSlot) && s.hasTable(2, _visualSlot) && !s.hasTable(1, _textSlot), 'table_set bits');
  c.that(!s.hasTable(2, 128) && !s.hasTable(2, -1), 'slot outside 0..127 never attached');
  c.eq([s.x(2), s.y(2), s.width(2), s.height(2)].join(','), [8.0, 16.0, 100.5, 20.0].join(','), 'rect');
  c.eq(s.childCount(1), 2, 'child count');
  c.eq(s.childCount(2), 0, 'leaf child count');
  c.eq(s.childCount(3), 0, 'dead node child count');
  c.eq(s.childCount(0), 0, 'null slot child count');
  c.eq(s.childCount(-1), 0, 'negative index child count');
  c.eq(s.childCount(4), 0, 'past-capacity index child count');
  c.eq(s.children(1).join(','), [2 | (5 << 24), 3 | (1 << 24)].join(','), 'children are raw ids');
  c.eq(s.children(3).length, 0, 'dead node has no children');
  c.eq(s.dirtyIndices.join(','), '1,2', 'dirty');
  c.eq(s.removedIds.join(','), '${9 | (2 << 24)}', 'removed');

  final visual = s.findTable(VisualTable.key)!;
  c.that(identical(s.tableAtSlot(_visualSlot), visual), 'slot index');
  c.eq(s.tableAtSlot(200), null, 'slot out of range');
  c.eq(s.rowOf(visual, 2), 2, 'dense row = node index');
  c.eq(s.rowOf(visual, 3), -1, 'dense row requires attachment');
  c.eq(s.rowOf(null, 2), -1, 'absent table');
  c.eq(visual.color(2, VisualTable.background).packed, 0xFF2010F0, 'dense color');
  final text = s.tableAtSlot(_textSlot)!;
  c.eq(s.rowOf(text, 2), 0, 'sparse row via the published row index');
  c.eq(s.rowOf(text, 1), -1, 'sparse table not attached');
  // A dead slot with stale `table_set` bits resolves no row, dense or sparse.
  final staleBits = Uint32List.fromList(f.rows)..[3 * nodeRowWords + (_visualSlot >> 5)] |= 1 << (_visualSlot & 31);
  c.eq(f.open(rows: staleBits).rowOf(visual, 3), -1, 'dead slot with stale dense bit');
  // A recycled slot (generation 6) never resolves the previous owner's (generation 5) sparse row.
  final recycled = Uint32List.fromList(f.rows)..[2 * nodeRowWords + 7] = 6 | (0xFF << 8) | (1 << 24);
  final r = f.open(rows: recycled);
  c.eq(r.rowOf(r.tableAtSlot(_textSlot), 2), -1, 'sparse owner generation checked');
  c.eq(r.rowOf(r.tableAtSlot(_visualSlot), 2), 2, 'dense rows have no owner to check');
  // An empty table with a (dangling) owners view is dense, like C++ `is_sparse()`.
  final empty = TableReader(
      key: TextTable.key, slot: 9, words: 1, rowCount: 0, rows: ByteData(0), owners: ByteData(0));
  c.that(!empty.isSparse, 'rowCount 0 with owners is dense');
  c.eq(empty.rowOfNode(1), null, 'empty table resolves nothing');
  c.eq(s.str(text, 0, TextTable.text), 'héllo', 'str field decodes UTF-8');
  c.eq(s.text(0, 0), '', 'empty text');
  // A leading BOM is scene text, not stripped (dart:convert would drop it).
  final bom = f.open(text: Uint8List.fromList([0xEF, 0xBB, 0xBF, 0xEF, 0xBB, 0xBF, 0x78]));
  c.eq(bom.text(0, 7), '\uFEFF\uFEFFx', 'scene double BOM');
  c.eq(bom.text(0, 3), '\uFEFF', 'scene lone BOM');
  c.eq(bom.text(0, 7).length, 3, 'scene BOM length');
  c.throwsA<RangeError>(() => s.textBytes(2, 1), 'text inside a code point');
  c.throwsA<RangeError>(() => s.textBytes(4, 9), 'text past slab');

  // ---- ingress validation ------------------------------------------------------------------
  expectScene(c, SceneErrorKind.schemaMismatch, () => f.open(schema: Key64.zero), 'schema');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(capacity: 5), 'rows shorter than capacity');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(rects: Float32List(15)), 'rects shorter than capacity');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(capacity: -1), 'negative capacity');
  expectScene(c, SceneErrorKind.invalidUtf8, () => f.open(text: Uint8List.fromList([0xC3])), 'truncated UTF-8');
  // Child ranges are checked on read, not at open (O(changed) open).
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(children: Uint32List(1)).children(1), 'child range past slab');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(children: Uint32List(1)).childCount(1), 'childCount past slab');
  final badZeroLenOff = Uint32List.fromList(f.rows)
    ..[2 * nodeRowWords + 5] = 3
    ..[2 * nodeRowWords + 6] = 0;
  expectScene(
      c, SceneErrorKind.missingSlab, () => f.open(rows: badZeroLenOff).childCount(2), 'zero-len child range past slab');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(dirty: Uint32List.fromList([4])), 'dirty index >= capacity');
  expectScene(c, SceneErrorKind.invalidTable, () => f.open(tables: [f.visual(), f.visual()]), 'duplicate slot');
  // dirtyResources must be strictly ascending (unsigned 32-bit order).
  c.eq(f.open(dirtyResources: Uint32List.fromList([1, 9, 0x80000000])).dirtyResources.length, 3, 'ascending dirtyResources');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(dirtyResources: Uint32List.fromList([9, 3])), 'descending dirtyResources');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(dirtyResources: Uint32List.fromList([3, 3])), 'duplicate dirtyResources');
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(dirtyResources: Uint32List.fromList([0x80000000, 1])), 'unsigned order dirtyResources');
  final huge = Uint32List.fromList(f.rows)..[1 * nodeRowWords + 5] = 0xFFFFFFFF;
  expectScene(c, SceneErrorKind.missingSlab, () => f.open(rows: huge).childCount(1), 'hostile child offset cannot wrap');
  final stale = Uint32List.fromList(f.rows)
    ..[1 * nodeRowWords + 6] = 0
    ..[3 * nodeRowWords + 5] = 99; // dead node 3 keeps a stale out-of-slab range
  c.eq(f.open(children: Uint32List(0), rows: stale).childCount(1), 0, 'dead nodes with stale child ranges are not validated');
  c.eq(f.open(children: Uint32List(0), rows: stale).childCount(3), 0, 'dead node childCount skips stale range');

  // ---- generated core table layouts ---------------------------------------------------------
  c.that(!TextTable.dense && VisualTable.dense, 'storage');
  c.eq(VisualTable.defaults.length, VisualTable.words, 'defaults cover every word');
  c.that(TypographyTable.inherited && TypographyTable.fontSize.fits(TypographyTable.words), 'typography inherited');
  c.eq(f32FromBits(TypographyTable.defaults[TypographyTable.fontSize.word]), 16.0, 'typography default font size');
  c.eq(NvOverflow.hidden, 1, 'word enum value');
  c.eq(NvAriaTriState.trueValue, 1, 'reserved-word variant renamed');
  c.eq((TypographyTable.fontStyle.explicitBit, TypographyTable.fontStyle.inherits), (7, true), 'typography explicitBit');
  c.eq(InteractionTable.eventsWord, 0, 'interaction eventsWord');
  c.eq(NvInteractionEventSet.press, 1, 'interaction event set bit');
  c.eq(NvTextDecoration.lineThrough, 4, 'text decoration bit');

  // ---- inheritedRowOf (explicit mask + ancestor walk + cycle termination) -------------------
  const typoSlot = 12;
  final inhRows = Uint32List.fromList(f.rows);
  inhRows[1 * nodeRowWords + (typoSlot >> 5)] |= 1 << (typoSlot & 31);
  inhRows[2 * nodeRowWords + (typoSlot >> 5)] |= 1 << (typoSlot & 31);
  final typoWords = Uint32List(2 * TypographyTable.words)
    ..[0] = (1 << TypographyTable.color.explicitBit) | (1 << TypographyTable.fontSize.explicitBit)
    ..[TypographyTable.words] = 1 << TypographyTable.fontSize.explicitBit;
  final typoTable = TableReader.sparse(
    key: TypographyTable.key,
    slot: typoSlot,
    words: TypographyTable.words,
    rows: ByteData.sublistView(typoWords),
    owners: [1, 2 | (5 << 24)],
  );
  final inhScene = f.open(rows: inhRows, tables: [f.visual(), f.textTable(), typoTable]);
  c.eq(inhScene.inheritedRowOf(typoTable, 2, TypographyTable.fontSize), 1, 'child override wins');
  c.eq(inhScene.inheritedRowOf(typoTable, 2, TypographyTable.color), 0, 'unset field inherits parent row');
  c.eq(inhScene.inheritedRowOf(typoTable, 2, TypographyTable.fontStyle), -1, 'unset everywhere -> -1');
  final noInhField = FieldSpec(1, FieldKind.u32, explicitBit: TypographyTable.color.explicitBit, inherits: false);
  c.eq(inhScene.inheritedRowOf(typoTable, 2, noInhField), -1, 'non-inheriting field does not walk parent');
  // Cyclic parent chain terminates cleanly.
  final cyclicRows = Uint32List.fromList(inhRows)..[1 * nodeRowWords + 4] = 2 | (5 << 24);
  final cyclicScene = f.open(rows: cyclicRows, tables: [f.visual(), f.textTable(), typoTable]);
  c.eq(cyclicScene.inheritedRowOf(typoTable, 2, TypographyTable.fontStyle), -1, 'cyclic parent chain terminates');

  // Top-layer overlay decoding and ingress validation.
  Uint32List mkOv(int nid, double x, double y, double w, double h, int flags, int layer,
      [int pad = 0, int color = 0, int anchor = 0]) {
    final words = Uint32List(overlayItemWords);
    final floats = Float32List.sublistView(words);
    words[0] = nid;
    floats[1] = x;
    floats[2] = y;
    floats[3] = w;
    floats[4] = h;
    words[5] = (flags & 0xFFFF) | ((layer & 0xFF) << 16) | ((pad & 0xFF) << 24);
    words[6] = color;
    words[7] = anchor;
    return words;
  }

  final live2 = 2 | (5 << 24);
  // Slot 2 hoisted (the open overlay), slot 3 hidden (a closed overlay root).
  final states = Uint8List.fromList([nvTopLayerStateNone, nvTopLayerStateNone, nvTopLayerStateHoisted, nvTopLayerStateHidden]);
  SceneReader openOv(Uint32List ov, [Uint8List? tl, int closeTarget = 0, int topmostModal = 0]) => f.open(
      overlays: ov,
      facts: sceneFactEntries(topLayerStates: tl ?? states, boxKinds: Uint8List(states.length), closeTarget: closeTarget, topmostModal: topmostModal));
  final ovScene = openOv(mkOv(live2, 40, 50, 200, 120,
      nvOverlayFlagModal | nvOverlayFlagBackdropScrim | nvOverlayFlagCloseOnEscape, 2, 0, 0xC8030201));
  final ov = ovScene.overlays;
  c.eq(ov.count, 1, 'overlay count');
  c.eq(ov.nodeId(0), live2, 'overlay nodeId');
  c.eq(ov.x(0), 40.0, 'overlay x');
  c.eq(ov.y(0), 50.0, 'overlay y');
  c.eq(ov.width(0), 200.0, 'overlay width');
  c.eq(ov.height(0), 120.0, 'overlay height');
  c.eq(ov.layer(0), 2, 'overlay layer');
  c.that(ov.isModal(0) && ov.hasBackdropScrim(0) && !ov.lightDismiss(0) && ov.flags(0) & nvOverlayFlagCloseOnEscape != 0, 'overlay flags');
  c.eq(ov.backdropColor(0), 0xC8030201, 'overlay backdrop color roundtrip');
  c.eq(ov.anchorNodeId(0), 0, 'unanchored overlay');
  c.throwsA<RangeError>(() => ov.nodeId(1), 'overlay index out of range');
  final live1 = ovScene.nodeId(1);
  c.that(ovScene.isLive(1), 'anchor fixture slot is live');
  c.eq(openOv(mkOv(live2, 0, 0, 10, 10, 0, 1, 0, 0, live1)).overlays.anchorNodeId(0), live1, 'overlay anchor');
  expectScene(c, SceneErrorKind.invalidOverlay,
      () => openOv(mkOv(live2, 0, 0, 10, 10, 0, 1, 0, 0, 1 | ((ovScene.generation(1) + 1) << 24))), 'stale anchor');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, 10, 10, 0, 1, 0, 0, 99)), 'anchor out of range');
  c.eq(ov.find(live2), 0, 'find hit');
  c.eq(ov.find(0xDEAD), -1, 'find miss');
  c.eq(ov.topLayerState(live2), nvTopLayerStateHoisted, 'hoisted overlay root');
  c.eq(ov.topLayerState(3 | (ovScene.generation(3) << 24)), nvTopLayerStateNone, 'a dead slot reads NONE');
  c.eq(ov.topLayerState(2 | (9 << 24)), nvTopLayerStateNone, 'stale generation');
  c.eq(ov.topLayerState(99), nvTopLayerStateNone, 'out of range');
  expectScene(c, SceneErrorKind.invalidOverlay,
      () => openOv(Uint32List.fromList([...mkOv(live2, 0, 0, 1, 1, 0, 1), ...mkOv(live2, 0, 0, 1, 1, 0, 1)])),
      'duplicate overlay node');
  // Scene facts: read back, then every table / element / cross-fact violation.
  final open = mkOv(live2, 0, 0, 10, 10, nvOverlayFlagModal, 1);
  final owned = openOv(open, null, live2, live2);
  c.eq((owned.facts.closeTarget, owned.facts.topmostModal), (live2, live2), 'close target / topmost modal facts');
  c.eq(ovScene.facts.closeTarget, 0, 'no close target by default');
  c.eq(closeRequestKeys.join(','), 'Escape,GoBack', 'generated close keys');
  c.that(isCloseRequestKey(closeKeyGoBack) && !isCloseRequestKey('Esc') && !isCloseRequestKey('escape'), 'no legacy Esc, exact');
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openOv(Uint32List(0), Uint8List(3)), 'short topLayerStates');
  expectScene(c, SceneErrorKind.invalidSceneFact,
      () => openOv(Uint32List(0), Uint8List.fromList([0, nvTopLayerStateHidden + 1, 0, 0])), 'state out of range');
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openOv(open, null, 2 | (9 << 24)), 'stale close target');
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openOv(open, null, 0, 99), 'modal out of range');
  expectScene(c, SceneErrorKind.invalidSceneFact,
      () => openOv(open, null, 0, 3 | (ovScene.generation(3) << 24)), 'dead modal slot');
  expectScene(c, SceneErrorKind.invalidTopLayerState, () => openOv(open, null, 0, live1), 'modal not hoisted');
  expectScene(c, SceneErrorKind.invalidTopLayerState, () => openOv(open, null, live1), 'close target not hoisted');
  final good = sceneFactEntries(topLayerStates: states, boxKinds: Uint8List(states.length));
  SceneReader openFacts(List<SceneFactEntry> facts) => f.open(overlays: open, facts: facts);
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openFacts(good.sublist(1)), 'missing fact');
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openFacts([...good, good[1]]), 'duplicate fact');
  final g1 = good[1];
  expectScene(c, SceneErrorKind.invalidSceneFact,
      () => openFacts([...good, SceneFactEntry(g1.idLo ^ 1, g1.idHi, g1.stride, g1.count, g1.data)]), 'unknown fact');
  expectScene(c, SceneErrorKind.invalidSceneFact,
      () => openFacts([good[0], SceneFactEntry(g1.idLo, g1.idHi, 2, g1.count, g1.data), good[2], good[3]]), 'scalar stride');
  expectScene(c, SceneErrorKind.invalidSceneFact, () => openFacts([...good.sublist(0, 3), SceneFactEntry(good[3].idLo, good[3].idHi, 1, 4, Uint8List.fromList([0, nvBoxKindNone + 1, 0, 0]))]), 'box kind out of range');
  expectScene(c, SceneErrorKind.invalidTopLayerState,
      () => openOv(mkOv(live2, 0, 0, 10, 10, 0, 1), Uint8List.fromList([0, 0, nvTopLayerStateHidden, 0])), 'overlay not hoisted');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(3 | (1 << 24), 0, 0, 10, 10, 0, 1)), 'dead overlay node');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(2 | (9 << 24), 0, 0, 10, 10, 0, 1)), 'stale overlay gen');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, double.nan, 0, 10, 10, 0, 1)), 'NaN overlay x');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, -1, 10, 0, 1)), 'neg overlay width');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, 10, 10, 0, nvOverlayLayerMax + 1)), 'bad overlay layer');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, 10, 10, 0x80, 1)), 'bad overlay flags');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, 10, 10, nvOverlayFlagMask + 1, 1)), 'unknown overlay flag');
  expectScene(c, SceneErrorKind.invalidOverlay, () => openOv(mkOv(live2, 0, 0, 10, 10, 0, 1, 12)), 'placement past max');
}
