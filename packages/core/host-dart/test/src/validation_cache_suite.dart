import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';
import 'table_scene_suite.dart' show expectScene;

const Key64 _schema = Key64(0x54181C0E, 0x9CA6E2D1);

final class _CacheFixture {
  _CacheFixture([this.capacity = 4])
      : rows = Uint32List(capacity * nodeRowWords),
        rects = Float32List(capacity * layoutRectFloats),
        n2p = Uint32List(capacity)..fillRange(0, capacity, paragraphNone) {
    // Node 1 = live root.
    rows[1 * nodeRowWords + 7] = 0 | (0xFF << 8) | (1 << 24);
    n2p[1] = 0;

    paragraphs[0] = 1; // ownerNodeId = root
    paragraphs[1] = 0; // textOff
    paragraphs[2] = paraText.length; // textLen
    paragraphs[3] = 0; // runOff
    paragraphs[4] = 1; // runLen

    paragraphRuns[0] = 0; // textOff
    paragraphRuns[1] = paraText.length; // textLen
    paragraphRuns[2] = 1; // nodeId
    ByteData.sublistView(paragraphRuns).setFloat32(5 * 4, 14.0, Endian.little);
  }

  final int capacity;
  final Uint32List rows;
  final Float32List rects;
  final Uint8List text = Uint8List.fromList([0x68, 0xC3, 0xA9, 0x6C, 0x6C, 0x6F]); // "héllo"
  final Uint32List children = Uint32List(0);
  final Uint32List dirty = Uint32List.fromList([1]);
  final Uint32List removed = Uint32List(0);
  final Uint32List n2p;
  final Uint32List paragraphs = Uint32List(paragraphSpanWords);
  final Uint32List paragraphRuns = Uint32List(textRunWords);
  final Uint8List paraText = Uint8List.fromList([0x68, 0xC3, 0xA9, 0x20, 0x6F, 0x6B]); // "hé ok"

  SceneReader open({
    required SceneValidationCache cache,
    Key64 schemaHash = _schema,
    int sceneEpoch = 1,
    Key64 textSlabEpoch = const Key64(10, 0),
    Key64 paragraphEpoch = const Key64(20, 0),
    Uint8List? textSlab,
    Uint8List? paragraphText,
    int textSlabAddr = 0,
    int paragraphTextAddr = 0,
  }) =>
      SceneReader(
        expectedSchema: _schema,
        schemaHash: schemaHash,
        frameId: const Key64(1, 0),
        nodeCapacity: capacity,
        rows: rows,
        rects: rects,
        textSlab: textSlab ?? text,
        childrenSlab: children,
        dirtyIndices: dirty,
        removedIds: removed,
        facts: sceneFactEntries(
          topLayerStates: Uint8List(capacity),
          boxKinds: Uint8List(capacity),
        ),
        sceneEpoch: sceneEpoch,
        textSlabEpoch: textSlabEpoch,
        paragraphEpoch: paragraphEpoch,
        nodeToParagraph: n2p,
        paragraphs: paragraphs,
        paragraphRuns: paragraphRuns,
        paragraphText: paragraphText ?? paraText,
        validationCache: cache,
        textSlabAddr: textSlabAddr,
        paragraphTextAddr: paragraphTextAddr,
      );
}

void runValidationCache(Check c) {
  final f = _CacheFixture();
  final cache = SceneValidationCache();

  // 1. Cold miss.
  f.open(cache: cache);
  c.that(cache.valid && !cache.lastTextSlabCached && !cache.lastParagraphCached, 'cold miss');

  // 2. Steady-state cache hit.
  f.open(cache: cache);
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 'steady-state hit');

  // 3. Text buffer identity change invalidates both text and paragraph.
  final textCopy = Uint8List.fromList(f.text);
  f.open(cache: cache, textSlab: textCopy);
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'text buffer change invalidates both');
  f.open(cache: cache, textSlab: textCopy);
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 're-warmed on text copy');

  // 4. Paragraph buffer identity change keeps text cached, re-validates paragraph.
  final paraCopy = Uint8List.fromList(f.paraText);
  f.open(cache: cache, textSlab: textCopy, paragraphText: paraCopy);
  c.that(cache.lastTextSlabCached && !cache.lastParagraphCached, 'para buffer change keeps text cached');

  // 5. Text slab length change invalidates both.
  f.open(cache: cache);
  f.open(cache: cache);
  f.open(cache: cache, textSlab: Uint8List.sublistView(f.text, 0, 3));
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'text length change invalidates both');

  // 6. textSlabEpoch bump invalidates BOTH text and paragraph.
  f.open(cache: cache);
  f.open(cache: cache);
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 'warm before text epoch bump');
  f.open(cache: cache, textSlabEpoch: const Key64(11, 0));
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'text epoch bump invalidates both');

  // 7. paragraphEpoch bump keeps text cached, re-validates paragraph.
  f.open(cache: cache, textSlabEpoch: const Key64(11, 0));
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 'warm before para epoch bump');
  f.open(cache: cache, textSlabEpoch: const Key64(11, 0), paragraphEpoch: const Key64(21, 0));
  c.that(cache.lastTextSlabCached && !cache.lastParagraphCached, 'para epoch bump keeps text cached');

  // 8. nodeCapacity change invalidates paragraph while keeping text cached.
  f.open(cache: cache, textSlabEpoch: const Key64(11, 0), paragraphEpoch: const Key64(21, 0));
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 'warm before capacity change');
  final f5 = _CacheFixture(5);
  f5.open(cache: cache, textSlab: f.text, textSlabEpoch: const Key64(11, 0), paragraphEpoch: const Key64(21, 0));
  c.that(cache.lastTextSlabCached && !cache.lastParagraphCached, 'capacity change keeps text cached');

  // 9. sceneEpoch change invalidates both.
  f.open(cache: cache);
  f.open(cache: cache);
  f.open(cache: cache, sceneEpoch: 2);
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'sceneEpoch change invalidates both');

  // 10. Native address matching (FFI path: fresh TypedData wrapper over same C address hits cache).
  f.open(cache: cache, textSlab: Uint8List.fromList(f.text), textSlabAddr: 0x1000, paragraphTextAddr: 0x2000);
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'ffi addr cold miss');
  f.open(cache: cache, textSlab: Uint8List.fromList(f.text), textSlabAddr: 0x1000, paragraphTextAddr: 0x2000);
  c.that(cache.lastTextSlabCached && cache.lastParagraphCached, 'ffi addr steady hit');
  f.open(cache: cache, textSlab: Uint8List.fromList(f.text), textSlabAddr: 0x1008, paragraphTextAddr: 0x2000);
  c.that(!cache.lastTextSlabCached && !cache.lastParagraphCached, 'ffi addr change invalidates both');

  // 11. Hostile invalid UTF-8 with epoch == 0 is rejected and never cached.
  cache.reset();
  expectScene(
    c,
    SceneErrorKind.invalidUtf8,
    () => f.open(
      cache: cache,
      textSlabEpoch: const Key64(0, 0),
      paragraphEpoch: const Key64(0, 0),
      textSlab: Uint8List.fromList([0xFF, 0xFE, 0x80]),
    ),
    'hostile epoch=0 invalid utf8',
  );
  c.that(!cache.valid && !cache.lastTextSlabCached && !cache.lastParagraphCached, 'hostile frame never cached');

  // 12. Rejected frame resets cache so subsequent frame with prior cached key re-validates.
  f.open(cache: cache);
  f.open(cache: cache);
  c.that(cache.valid && cache.lastTextSlabCached && cache.lastParagraphCached, 'warm before reject');
  expectScene(
    c,
    SceneErrorKind.schemaMismatch,
    () => f.open(cache: cache, schemaHash: const Key64(1, 0)),
    'bad schema rejects',
  );
  c.that(!cache.valid, 'rejected frame resets cache');
  f.open(cache: cache);
  c.that(cache.valid && !cache.lastTextSlabCached && !cache.lastParagraphCached, 'post-reject re-validates');
}
