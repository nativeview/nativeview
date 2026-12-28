import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart'
    show EventBatch, Key64, RuntimeEvent, Xxh64Hasher, constId, write32LE;
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

final class TextInputCheck {
  int passed = 0, failed = 0;
  final List<String> failures = [];
  void eq(Object? actual, Object? expected, String label) {
    if (actual == expected) { passed++; } else { failed++; failures.add('$label: expected $expected, got $actual'); }
  }
  void ok(bool cond, String label) {
    if (cond) { passed++; } else { failed++; failures.add('$label: assertion failed'); }
  }
}

void runTextInputSuite(TextInputCheck c) {
  // Generated table metadata & event discriminants / listeners.
  c.eq(TextInputTable.key, constId('nv.text_input'), 'TextInputTable.key');
  c.eq(TextInputTable.words, 24, 'TextInputTable.words');
  c.eq(TextInputTable.dense, false, 'TextInputTable.dense');
  c.eq(TextInputTable.eventsWord, 0, 'TextInputTable.eventsWord');
  c.eq(NvTextInputTables.all.length, 2, 'NvTextInputTables.all.length');
  c.eq(NvTextInputTables.all.first.name, 'nv.text_input', 'NvTextInputTables.all.first.name');
  c.eq(TextInputTable.eventChange, 0, 'eventChange');
  c.eq(TextInputTable.eventSubmit, 1, 'eventSubmit');
  c.eq(TextInputTable.eventCompositionStart, 2, 'eventCompositionStart');
  c.eq(TextInputTable.eventCompositionUpdate, 3, 'eventCompositionUpdate');
  c.eq(TextInputTable.eventCompositionEnd, 4, 'eventCompositionEnd');
  c.eq(TextInputTable.eventSelectionChange, 5, 'eventSelectionChange');
  c.eq(TextInputTable.eventSelectionRect, 6, 'eventSelectionRect');
  c.eq(TextInputTable.listenerSelectionChange, 32, 'listenerSelectionChange');
  c.eq(TextInputTable.listenerSelectionRect, 64, 'listenerSelectionRect');
  c.eq(NvTextInputEventSet.selectionRect, 64, 'NvTextInputEventSet.selectionRect');
  c.eq(textInputEventBit(TextInputTable.eventSelectionRect), TextInputTable.listenerSelectionRect, 'bit selRect');
  c.eq(textInputEventBit(-1), 0, 'bit negative');
  c.eq(textInputEventBit(7), 0, 'bit out of range');
  const sampleRect = NvTextSelectionRect(x: 12.5, y: 24.0, width: 48.0, height: 18.0, isRange: true, rtl: true, composing: true, queryGen: 4);
  c.eq(decodeTextInputSelectionRectPayload(sampleRect.toPayload()), sampleRect, 'rect payload roundtrip');
  final rectTracker = NvControlledSelectionRect();
  const liveRect = NvTextSelectionRect(x: 4.0, y: 8.0, width: 2.0, height: 16.0);
  c.eq(rectTracker.shouldEmit(liveRect), true, 'rect first live emit');
  c.eq(rectTracker.shouldEmit(liveRect), false, 'rect dedup');
  rectTracker.onUnsubscribed();
  c.eq(rectTracker.shouldEmit(liveRect), true, 'rect re-emit after unsubscribe');
  c.eq(rectTracker.shouldRunQuery(1), true, 'rect query gen 1');
  c.eq(rectTracker.shouldRunQuery(1), false, 'rect query gen 1 dedup');
  c.eq(rectTracker.shouldRunQuery(0), false, 'rect query gen reset');
  c.eq(rectTracker.shouldRunQuery(1), true, 'rect query gen re-arm');

  // Generated value sets.
  c.eq(NvInputKind.text, 0, 'NvInputKind.text');
  c.eq(NvInputKind.password, 2, 'NvInputKind.password');
  c.eq(NvInputKind.hidden, 9, 'NvInputKind.hidden');
  c.eq(NvInputMode.text, 0, 'NvInputMode.text');
  c.eq(NvInputMode.decimal, 5, 'NvInputMode.decimal');
  c.eq(NvInputMode.search, 6, 'NvInputMode.search');
  c.eq(NvAutofillHint.off, 0, 'NvAutofillHint.off');
  c.eq(NvAutofillHint.oneTimeCode, 8, 'NvAutofillHint.oneTimeCode');
  c.eq(NvAutofillHint.ccCsc, 15, 'NvAutofillHint.ccCsc');

  // Hint resolution helpers.
  c.eq(effectiveInputMode(NvInputMode.text, NvInputKind.email), NvInputMode.email, 'kind->email');
  c.eq(effectiveInputMode(NvInputMode.text, NvInputKind.number), NvInputMode.decimal, 'kind->decimal');
  c.eq(effectiveInputMode(NvInputMode.numeric, NvInputKind.email), NvInputMode.numeric, 'explicit mode wins');
  c.eq(isSecureInput(false, NvInputKind.password), true, 'password kind is secure');
  c.eq(isSecureInput(true, NvInputKind.text), true, 'secure flag');
  c.eq(isSecureInput(false, NvInputKind.text), false, 'plain text not secure');

  // Controlled text sync, async FIFO, value_gen reset, and nested hostWrite.
  final ctrl = NvControlledText();
  c.eq(ctrl.appPublished('1', '', valueGen: 0), true, 'initial publish writes');
  c.eq(ctrl.userEdited('12'), true, 'user edit dispatched');
  c.eq(ctrl.userEdited('12'), false, 'duplicate edit ignored');
  c.eq(ctrl.appPublished('12', '12', valueGen: 0), false, 'echo absorbed');
  c.eq(ctrl.appAnswered('12'), false, 'accepted sync answer');

  // Rejected sync edit writes back.
  c.eq(ctrl.userEdited('12a'), true, 'edit 12a');
  c.eq(ctrl.appAnswered('12'), true, 'rejected edit writes back');
  c.eq(ctrl.appValue, '12', 'appValue preserved');
  c.eq(ctrl.userEdited('12'), false, 'post-write notification ignored');

  // Async in-flight FIFO + value_gen forced reset.
  c.eq(ctrl.userEdited('a'), true, 'async a');
  c.eq(ctrl.userEdited('ab'), true, 'async ab');
  c.eq(ctrl.appPublished('a', 'ab', valueGen: 0), false, 'stale echo absorbed');
  c.eq(ctrl.appPublished('12', 'ab', valueGen: 1), true, 'value_gen bump forces reset');
  c.eq(ctrl.lastValueGen, 1, 'lastValueGen updated');

  // Nested withHostWrite suppresses re-entrant edit notifications.
  ctrl.withHostWrite(() {
    c.eq(ctrl.writing, true, 'writing outer');
    c.eq(ctrl.userEdited('blocked'), false, 'blocked inside hostWrite');
    ctrl.withHostWrite(() {
      c.eq(ctrl.writing, true, 'writing inner');
    });
    c.eq(ctrl.writing, true, 'still writing after inner');
  });
  c.eq(ctrl.writing, false, 'writing cleared');

  // 32-entry FIFO eviction: e0 is evicted while e1..e32 remain in flight.
  final fifo = NvControlledText();
  c.eq(fifo.appPublished('', ''), true, 'fifo init');
  for (var i = 0; i <= 32; i++) {
    c.eq(fifo.userEdited('e$i'), true, 'fifo edit e$i');
  }
  c.eq(fifo.appPublished('e1', 'e32'), false, 'fifo e1 still in flight');
  c.eq(fifo.appPublished('e32', 'e32'), false, 'fifo e32 still in flight');
  c.eq(fifo.appPublished('reset', 'e32'), true, 'fifo genuine change writes');

  // `A -> B -> A` echo race: unchanged appValue frame must NOT evict ['B', 'A'].
  final aba = NvControlledText();
  c.eq(aba.appPublished('A', ''), true, 'aba init');
  c.eq(aba.userEdited('B'), true, 'aba B');
  c.eq(aba.userEdited('A'), true, 'aba A');
  c.eq(aba.appPublished('A', 'A'), false, 'aba unrelated unchanged frame');
  c.eq(aba.appPublished('B', 'A'), false, 'aba delayed echo B absorbed');
  c.eq(aba.appPublished('A', 'A'), false, 'aba echo A absorbed');
  c.eq(aba.appPublished('C', 'A'), true, 'aba genuine external change');

  // Same-generation delayed echo (`A@0 -> B -> C -> B@0`) preserves newer typing `C`.
  final lag = NvControlledText();
  c.eq(lag.appPublished('A', '', valueGen: 10), true, 'lag init');
  c.eq(lag.userEdited('B'), true, 'lag B');
  c.eq(lag.userEdited('C'), true, 'lag C');
  c.eq(lag.appPublished('B', 'C', valueGen: 10), false, 'same-gen delayed echo B absorbed');
  c.eq(lag.lastValueGen, 10, 'lag gen stays 10');
  c.eq(lag.appPublished('C', 'C', valueGen: 10), false, 'same-gen echo C absorbed');
  c.eq(lag.userEdited('abc'), true, 'lag abc');
  c.eq(lag.appAnswered('abc', valueGen: 12), false, 'sync answer updates gen');
  c.eq(lag.lastValueGen, 12, 'lastValueGen after sync answer');

  // Explicit generation-bumped reset to intermediate edit (`A@0 -> B -> C -> B@1`)
  // unconditionally resets to `B` and clears the echo queue.
  final reset = NvControlledText();
  c.eq(reset.appPublished('A', '', valueGen: 0), true, 'reset init');
  c.eq(reset.userEdited('B'), true, 'reset user B');
  c.eq(reset.userEdited('C'), true, 'reset user C');
  c.eq(reset.appPublished('B', 'C', valueGen: 1), true, 'bumped valueGen resets to intermediate B');
  c.eq(reset.appValue, 'B', 'reset appValue is B');
  c.eq(reset.lastValueGen, 1, 'reset gen updated');
  c.eq(reset.appPublished('C', 'B', valueGen: 1), true, 'echo queue cleared so C is not absorbed');

  // ABA & repeated resets (`A@0 -> user B -> app B@1 -> user C -> app B@2`).
  final rep = NvControlledText();
  c.eq(rep.appPublished('A', '', valueGen: 0), true, 'rep init');
  c.eq(rep.userEdited('B'), true, 'rep user B');
  c.eq(rep.appPublished('B', 'B', valueGen: 1), false, 'rep B@1 already shown, clears queue');
  c.eq(rep.lastValueGen, 1, 'rep gen 1');
  c.eq(rep.userEdited('C'), true, 'rep user C');
  c.eq(rep.appPublished('B', 'C', valueGen: 2), true, 'rep B@2 forces reset to B');
  c.eq(rep.appValue, 'B', 'rep appValue B');
  c.eq(rep.lastValueGen, 2, 'rep gen 2');

  // >32-edit FIFO overflow + bumped valueGen reset to an in-flight entry (`e1`).
  final fifoGen = NvControlledText();
  c.eq(fifoGen.appPublished('', '', valueGen: 0), true, 'fifoGen init');
  for (var i = 0; i <= NvControlledText.maxInFlight; i++) {
    c.eq(fifoGen.userEdited('e$i'), true, 'fifoGen edit e$i');
  }
  c.eq(fifoGen.appPublished('e1', 'e32', valueGen: 1), true, 'fifoGen bumped gen resets to e1');
  c.eq(fifoGen.appValue, 'e1', 'fifoGen appValue e1');
  c.eq(fifoGen.lastValueGen, 1, 'fifoGen gen 1');

  // 32-bit value_gen wraparound (`0xFFFFFFFF -> 0 -> 1`) under both Dart VM and dart2js.
  final wrap = NvControlledText();
  c.eq(wrap.appPublished('init', '', valueGen: 0xFFFFFFFF), true, 'wrap init');
  c.eq(wrap.lastValueGen, 0xFFFFFFFF, 'wrap max u32');
  c.eq(wrap.userEdited('typed'), true, 'wrap typed');
  c.eq(wrap.appPublished('init', 'typed', valueGen: 0), true, 'wrap 0xFFFFFFFF -> 0 resets');
  c.eq(wrap.lastValueGen, 0, 'wrap gen 0');
  c.eq(wrap.userEdited('typed2'), true, 'wrap typed2');
  c.eq(wrap.appPublished('init', 'typed2', valueGen: 1), true, 'wrap 0 -> 1 resets');
  c.eq(wrap.lastValueGen, 1, 'wrap gen 1');

  // Deferred valueGen reset across active IME composition (including resetting to an intermediate
  // in-flight edit): replays on cancel, clears on edit.
  final comp = NvControlledText();
  c.eq(comp.appPublished('A', '', valueGen: 1), true, 'comp init');
  c.eq(comp.userEdited('B'), true, 'comp local B');
  c.eq(comp.userEdited('C'), true, 'comp local C');
  comp.deferAppValue('B', valueGen: 2);
  c.eq(comp.hasPendingPublish, true, 'comp pending set');
  c.eq(comp.lastValueGen, 1, 'comp gen not advanced while composing');
  c.eq(comp.replayPendingPublish('C'), true, 'comp cancel replays valueGen reset to B');
  c.eq(comp.appValue, 'B', 'comp appValue reset to B');
  c.eq(comp.lastValueGen, 2, 'comp gen advanced on replay');
  c.eq(comp.hasPendingPublish, false, 'comp pending cleared after replay');

  // New user edit clears pending publish without advancing lastValueGen.
  comp.deferAppValue('server', valueGen: 3);
  c.eq(comp.userEdited('committed'), true, 'comp commit edit');
  c.eq(comp.hasPendingPublish, false, 'comp pending cleared on commit');
  c.eq(comp.lastValueGen, 2, 'comp gen stays 2 until app answers');
  c.eq(comp.appPublished('server', 'committed', valueGen: 3), true, 'comp next frame resets');
  c.eq(comp.lastValueGen, 3, 'comp gen now 3');

  _runTextInputSpansSuite(c);
  _runTextInputSelectionSuite(c);
}

Uint8List _rawSpanWordsWithHash(List<int> words) {
  final bytes = Uint8List(words.length * 4);
  for (var i = 0; i < words.length; i++) {
    write32LE(bytes, i * 4, words[i]);
  }
  if (words.length >= NvTextInputSpans.headerWords) {
    final hash = (Xxh64Hasher(TextInputTable.spansResourceKind)..update(bytes, 12, bytes.length)).digest();
    write32LE(bytes, 4, hash.lo);
    write32LE(bytes, 8, hash.hi);
  }
  return bytes;
}

void _runTextInputSpansSuite(TextInputCheck c) {
  // Policy constants and resource kind match Rust schema.
  c.eq(TextInputTable.spansResourceKind, constId('nv.res.text_input_spans'), 'spansResourceKind');
  c.eq(nvMaxTextInputSpans, NvTextInputSpansPolicy.maxTextInputSpans, 'maxTextInputSpans');
  c.eq(nvMaxTextInputSpans, 2048, 'maxTextInputSpans value');
  c.eq(nvTextInputSpanFlagItalic, NvTextInputSpansPolicy.textInputSpanFlagItalic, 'flag italic');
  c.eq(nvTextInputSpanFlagUnderline, NvTextInputSpansPolicy.textInputSpanFlagUnderline, 'flag underline');
  c.eq(nvTextInputSpanFlagStrikethrough, NvTextInputSpansPolicy.textInputSpanFlagStrikethrough, 'flag strike');
  c.eq(nvTextInputSpanFlagMonospace, NvTextInputSpansPolicy.textInputSpanFlagMonospace, 'flag mono');
  c.eq(nvKnownTextInputSpanFlagsMask, 0x0F, 'known flags mask');

  // Canonical Rust 3-span wire format roundtrip.
  final bg0 = packTextInputSpanRgba(0xAA, 0xBB, 0xCC, 0x40);
  final fg2 = packTextInputSpanRgba(0x11, 0x22, 0x33, 0xFF);
  final rustWire = _rawSpanWordsWithHash(<int>[
    3, 0, 0,
    0, 4, 0, bg0, nvTextInputSpanFlagMonospace << 16,
    4, 10, 0, 0, 700 | (nvTextInputSpanFlagStrikethrough << 16),
    10, 15, fg2, 0, 1000 | ((nvTextInputSpanFlagItalic | nvTextInputSpanFlagUnderline) << 16),
  ]);
  final decoded = decodeTextInputSpans(rustWire);
  c.ok(decoded != null, 'rustWire decoded');
  if (decoded != null) {
    c.eq(decoded.length, 3, 'decoded.length');
    c.eq(decoded.isEmpty, false, 'decoded.isEmpty');
    c.ok(decoded.contentHash != const Key64(0, 0), 'contentHash non-zero');
    c.eq(decoded[0].startByte, 0, 's0.start');
    c.eq(decoded[0].endByte, 4, 's0.end');
    c.eq(decoded[0].backgroundChannels, (0xAA, 0xBB, 0xCC, 0x40), 's0.bg');
    c.eq(decoded[0].monospace, true, 's0.mono');
    c.eq(decoded[1].fontWeight, 700, 's1.weight');
    c.eq(decoded[1].strikethrough, true, 's1.strike');
    c.eq(decoded[2].colorChannels, (0x11, 0x22, 0x33, 0xFF), 's2.fg');
    c.eq(decoded[2].fontWeight, 1000, 's2.weight');
    c.eq(decoded[2].italic, true, 's2.italic');
    c.eq(decoded[2].underline, true, 's2.underline');
  }

  // Canonical encoder normalizes unsorted, overlapping, empty, over-weight, and unknown-flag spans.
  final encoded = encodeTextInputSpans(<NvTextInputSpan>[
    NvTextInputSpan(
      startByte: 10,
      endByte: 15,
      colorRgba: fg2,
      fontWeight: 1200,
      flags: nvTextInputSpanFlagItalic | nvTextInputSpanFlagUnderline | 0x80,
    ),
    const NvTextInputSpan(startByte: 5, endByte: 5),
    const NvTextInputSpan(startByte: 8, endByte: 6),
    NvTextInputSpan(startByte: 0, endByte: 4, backgroundRgba: bg0, flags: nvTextInputSpanFlagMonospace),
    const NvTextInputSpan(startByte: 2, endByte: 6, flags: nvTextInputSpanFlagStrikethrough),
    const NvTextInputSpan(startByte: 4, endByte: 10, fontWeight: 700, flags: nvTextInputSpanFlagStrikethrough),
  ]);
  c.eq(encoded.length, rustWire.length, 'encoded length parity');
  for (var i = 0; i < rustWire.length; i++) {
    c.eq(encoded[i], rustWire[i], 'encoded byte $i');
  }
  c.eq(decodeTextInputSpans(encoded), decoded, 'decoded equality');

  // Empty span buffer decodes cleanly.
  final emptyBuf = encodeTextInputSpans(const <NvTextInputSpan>[]);
  c.eq(emptyBuf.length, 12, 'empty len');
  final emptyDecoded = decodeTextInputSpans(emptyBuf);
  c.ok(emptyDecoded != null && emptyDecoded.isEmpty, 'empty decodes');

  // Reject malformed, tampered, overlapping, unsorted, bad-weight, unknown-flags, and oversized buffers.
  c.eq(decodeTextInputSpans(null), null, 'null rejected');
  c.eq(decodeTextInputSpans(Uint8List(0)), null, '0 bytes rejected');
  c.eq(decodeTextInputSpans(Uint8List(8)), null, '8 bytes rejected');
  c.eq(decodeTextInputSpans(Uint8List(13)), null, 'misaligned rejected');

  final badHash = Uint8List.fromList(rustWire);
  badHash[4] ^= 1;
  c.eq(decodeTextInputSpans(badHash), null, 'tampered hash rejected');
  c.eq(decodeTextInputSpans(rustWire.sublist(0, rustWire.length - 4)), null, 'truncated rejected');
  c.eq(decodeTextInputSpans(_rawSpanWordsWithHash(<int>[1, 0, 0, 4, 4, 0, 0, 0])), null, 'empty span rejected');
  c.eq(decodeTextInputSpans(_rawSpanWordsWithHash(<int>[1, 0, 0, 5, 4, 0, 0, 0])), null, 'reversed span rejected');
  c.eq(
    decodeTextInputSpans(_rawSpanWordsWithHash(<int>[2, 0, 0, 0, 4, 0, 0, 0, 3, 8, 0, 0, 0])),
    null,
    'overlapping span rejected',
  );
  c.eq(
    decodeTextInputSpans(_rawSpanWordsWithHash(<int>[2, 0, 0, 4, 8, 0, 0, 0, 0, 4, 0, 0, 0])),
    null,
    'unsorted span rejected',
  );
  c.eq(decodeTextInputSpans(_rawSpanWordsWithHash(<int>[1, 0, 0, 0, 4, 0, 0, 1001])), null, 'weight > 1000 rejected');
  c.eq(
    decodeTextInputSpans(_rawSpanWordsWithHash(<int>[1, 0, 0, 0, 4, 0, 0, (1 << 4) << 16])),
    null,
    'unknown flag bit rejected',
  );

  final overCount = nvMaxTextInputSpans + 1;
  final overWords = List<int>.filled(NvTextInputSpans.headerWords + overCount * NvTextInputSpans.entryWords, 0);
  overWords[0] = overCount;
  for (var i = 0; i < overCount; i++) {
    final base = NvTextInputSpans.headerWords + i * NvTextInputSpans.entryWords;
    overWords[base] = i * 2;
    overWords[base + 1] = i * 2 + 1;
  }
  c.eq(decodeTextInputSpans(_rawSpanWordsWithHash(overWords)), null, 'count > MAX_TEXT_INPUT_SPANS rejected');

  // UTF-8 -> UTF-16 clamping parity with Rust clamp_span_to_text across ASCII, Latin, Arabic, CJK, emoji.
  c.eq(clampSpanUtf8ToUtf16('hello world', 0, 5), (0, 5), 'ascii start');
  c.eq(clampSpanUtf8ToUtf16('hello world', 6, 999), (6, 11), 'ascii clamp end');
  c.eq(clampSpanUtf8ToUtf16('', 0, 4), null, 'empty text');
  c.eq(clampSpanUtf8ToUtf16('café!', 3, 5), (3, 4), 'accented 2-byte');
  c.eq(clampSpanUtf8ToUtf16('café!', 4, 5), null, 'accented mid-char');
  c.eq(clampSpanUtf8ToUtf16('سلام', 2, 6), (1, 3), 'arabic 2-byte');

  // "🚀你好a": 🚀 = 0..4 (u16 0..2), 你 = 4..7 (u16 2..3), 好 = 7..10 (u16 3..4), a = 10..11 (u16 4..5)
  const sample = '\u{1F680}\u4F60\u597Da';
  c.eq(clampSpanUtf8ToUtf16(sample, 0, 4), (0, 2), 'emoji exact');
  c.eq(clampSpanUtf8ToUtf16(sample, 1, 3), null, 'emoji mid-surrogate');
  c.eq(clampSpanUtf8ToUtf16(sample, 1, 7), (2, 3), 'emoji round-up to CJK');
  c.eq(clampSpanUtf8ToUtf16(sample, 5, 9), null, 'cjk mid-char');
  c.eq(clampSpanUtf8ToUtf16(sample, 7, 999), (3, 5), 'cjk to end');
  c.eq(clampSpanUtf8ToUtf16(sample, 99, 120), null, 'past end');

  // Single-pass forEachClamped matches clampSpanUtf8ToUtf16 identically.
  final multi = decodeTextInputSpans(
    encodeTextInputSpans(const <NvTextInputSpan>[
      NvTextInputSpan(startByte: 0, endByte: 2, colorRgba: 0xFF0000FF),
      NvTextInputSpan(startByte: 2, endByte: 3, colorRgba: 0xFF00FF00),
      NvTextInputSpan(startByte: 3, endByte: 7, colorRgba: 0xFFFF0000),
      NvTextInputSpan(startByte: 7, endByte: 999, colorRgba: 0xFF112233),
    ]),
  )!;
  final visited = <(int, int)>[];
  multi.forEachClamped(sample, (_, s, e) => visited.add((s, e)));
  c.eq(visited.length, 2, 'forEachClamped count');
  c.eq(visited[0], (2, 3), 'forEachClamped[0]');
  c.eq(visited[1], (3, 5), 'forEachClamped[1]');

  // Unsigned 32-bit masking parity (Dart VM vs dart2js): negative (-1), high-bit (0x80000000+),
  // and >32-bit out-of-range (0x100000005) offsets and colors mask identically via `& 0xFFFFFFFF`.
  final u32Encoded = encodeTextInputSpans(const <NvTextInputSpan>[
    // -1 masks to 0xFFFFFFFF >= 5 -> dropped
    NvTextInputSpan(startByte: -1, endByte: 5, colorRgba: -1),
    // 0x100000002..0x100000005 masks to 2..5, color masks to 0xFF112233, bg masks to 0xFFFFFFFF
    NvTextInputSpan(startByte: 0x100000002, endByte: 0x100000005, colorRgba: 0x2FF112233, backgroundRgba: -1),
    // 0x100000005..0x100000002 masks to 5..2 (start >= end) -> dropped
    NvTextInputSpan(startByte: 0x100000005, endByte: 0x100000002),
    // High-bit unsigned 32-bit range 0x80000000..0x80000004
    NvTextInputSpan(startByte: 0x80000000, endByte: 0x80000004, colorRgba: 0x80AABBCC),
    // Near-max unsigned 32-bit range ending at -1 (0xFFFFFFFF)
    NvTextInputSpan(startByte: 0xFFFFFFF0, endByte: -1, backgroundRgba: 0x80000001),
  ]);
  final u32Decoded = decodeTextInputSpans(u32Encoded);
  c.ok(u32Decoded != null, 'u32 masked spans decode cleanly');
  if (u32Decoded != null) {
    c.eq(u32Decoded.length, 3, 'u32 masked count');
    c.eq(u32Decoded[0].startByte, 2, 'u32[0].start');
    c.eq(u32Decoded[0].endByte, 5, 'u32[0].end');
    c.eq(u32Decoded[0].colorRgba, 0xFF112233, 'u32[0].color masked');
    c.eq(u32Decoded[0].backgroundRgba, 0xFFFFFFFF, 'u32[0].bg -1 masked');
    c.eq(u32Decoded[1].startByte, 0x80000000, 'u32[1].start high-bit');
    c.eq(u32Decoded[1].endByte, 0x80000004, 'u32[1].end high-bit');
    c.eq(u32Decoded[1].colorRgba, 0x80AABBCC, 'u32[1].color high-bit');
    c.eq(u32Decoded[2].startByte, 0xFFFFFFF0, 'u32[2].start near-max');
    c.eq(u32Decoded[2].endByte, 0xFFFFFFFF, 'u32[2].end -1 masked');
    c.eq(u32Decoded[2].backgroundRgba, 0x80000001, 'u32[2].bg high-bit');
  }

  // Zero-alpha RGBA (alpha byte == 0 with non-zero RGB) must be treated as inherit/none across
  // all platforms (consistent with Rust TextInputSpan::color/background/has_style).
  const zeroAlpha = NvTextInputSpan(
    startByte: 0,
    endByte: 4,
    colorRgba: 0x00112233,
    backgroundRgba: 0x00445566,
  );
  c.ok(!zeroAlpha.hasColor, 'alpha==0 foreground is inherited');
  c.ok(!zeroAlpha.hasBackground, 'alpha==0 background is none');
  c.ok(!zeroAlpha.hasStyle, 'alpha==0 only has no style');
  c.eq(zeroAlpha.colorChannels, null, 'alpha==0 colorChannels is null');
  c.eq(zeroAlpha.backgroundChannels, null, 'alpha==0 backgroundChannels is null');
}

void _runTextInputSelectionSuite(TextInputCheck c) {
  // "a🚀你b":
  // 'a': utf8 0..1, utf16 0..1
  // '🚀': utf8 1..5, utf16 1..3 (surrogate pair)
  // '你': utf8 5..8, utf16 3..4
  // 'b': utf8 8..9, utf16 4..5
  const s = 'a\u{1F680}\u4F60b';

  // UTF-8 -> UTF-16 clamping parity with Rust utf8_byte_to_utf16_offset.
  c.eq(utf8ByteToUtf16Offset(s, -5), 0, 'u8->u16 negative');
  c.eq(utf8ByteToUtf16Offset(s, 0), 0, 'u8->u16 0');
  c.eq(utf8ByteToUtf16Offset(s, 1), 1, 'u8->u16 1');
  c.eq(utf8ByteToUtf16Offset(s, 2), 1, 'u8->u16 mid-emoji 2');
  c.eq(utf8ByteToUtf16Offset(s, 4), 1, 'u8->u16 mid-emoji 4');
  c.eq(utf8ByteToUtf16Offset(s, 5), 3, 'u8->u16 after emoji');
  c.eq(utf8ByteToUtf16Offset(s, 6), 3, 'u8->u16 mid-cjk 6');
  c.eq(utf8ByteToUtf16Offset(s, 7), 3, 'u8->u16 mid-cjk 7');
  c.eq(utf8ByteToUtf16Offset(s, 8), 4, 'u8->u16 after cjk');
  c.eq(utf8ByteToUtf16Offset(s, 9), 5, 'u8->u16 end');
  c.eq(utf8ByteToUtf16Offset(s, 99), 5, 'u8->u16 oob');
  c.eq(utf8ByteToUtf16Offset('', 4), 0, 'u8->u16 empty');

  // UTF-16 -> UTF-8 clamping parity with Rust utf16_offset_to_utf8_byte.
  c.eq(utf16OffsetToUtf8Byte(s, -1), 0, 'u16->u8 negative');
  c.eq(utf16OffsetToUtf8Byte(s, 0), 0, 'u16->u8 0');
  c.eq(utf16OffsetToUtf8Byte(s, 1), 1, 'u16->u8 1');
  c.eq(utf16OffsetToUtf8Byte(s, 2), 1, 'u16->u8 mid-surrogate clamps down');
  c.eq(utf16OffsetToUtf8Byte(s, 3), 5, 'u16->u8 after surrogate');
  c.eq(utf16OffsetToUtf8Byte(s, 4), 8, 'u16->u8 after cjk');
  c.eq(utf16OffsetToUtf8Byte(s, 5), 9, 'u16->u8 end');
  c.eq(utf16OffsetToUtf8Byte(s, 99), 9, 'u16->u8 oob');
  c.eq(utf16OffsetToUtf8Byte('', 3), 0, 'u16->u8 empty');

  // UTF-16 boundary clamping (never splits surrogate pair).
  c.eq(clampUtf16Offset(s, -3), 0, 'clampU16 negative');
  c.eq(clampUtf16Offset(s, 1), 1, 'clampU16 leading surrogate');
  c.eq(clampUtf16Offset(s, 2), 1, 'clampU16 trailing surrogate snaps down');
  c.eq(clampUtf16Offset(s, 3), 3, 'clampU16 after emoji');
  c.eq(clampUtf16Offset(s, 99), 5, 'clampU16 oob');

  // 2-byte UTF-8 (accented Latin + Arabic) & multi-emoji ZWJ sequence.
  const latin = 'caf\u00E9!'; // c(0..1), a(1..2), f(2..3), é(3..5), !(5..6)
  c.eq(utf8ByteToUtf16Offset(latin, 4), 3, 'u8->u16 mid-2byte');
  c.eq(utf8ByteToUtf16Offset(latin, 5), 4, 'u8->u16 after 2byte');
  c.eq(utf16OffsetToUtf8Byte(latin, 4), 5, 'u16->u8 after 2byte');

  // NvTextSelection directional semantics, clamping, and UTF-16 roundtrip.
  const backSel = NvTextSelection(7, 3);
  final clamped = backSel.clamp(s);
  c.eq(clamped, const NvTextSelection(5, 1), 'selection clamp backward');
  c.eq(clamped.ordered, (1, 5), 'selection ordered');
  c.eq(clamped.start, 1, 'selection start');
  c.eq(clamped.end, 5, 'selection end');
  c.eq(clamped.caret, 1, 'selection caret == focus');
  c.eq(clamped.isCollapsed, false, 'selection not collapsed');
  c.eq(clamped.toUtf16Offsets(s), (3, 1), 'selection toUtf16Offsets preserves direction');
  c.eq(NvTextSelection.fromUtf16Offsets(s, 3, 2), const NvTextSelection(5, 1), 'fromUtf16Offsets clamps mid-surrogate');
  c.eq(const NvTextSelection.collapsed(5).isCollapsed, true, 'collapsed');

  // Unsigned 32-bit masking parity (Dart VM + dart2js).
  const masked = NvTextSelection(0x100000005, -1);
  c.eq(masked.anchor, 5, 'u32 mask anchor');
  c.eq(masked.focus, 0xFFFFFFFF, 'u32 mask focus');
  c.eq(masked.clamp(s), const NvTextSelection(5, 9), 'u32 max clamps to byte len');

  // Inline 6-word payload codec + EventBatch wire roundtrip.
  final payload = encodeTextInputSelectionPayload(const NvTextSelection(8, 1));
  c.eq(payload.length, 6, 'payload length 6');
  c.eq(payload[0], 8, 'payload[0] anchor');
  c.eq(payload[1], 1, 'payload[1] focus');
  c.eq(payload[2], NvTextInputSelectionPolicy.textInputEventSelectionPresent, 'payload[2] present sentinel');
  c.eq(payload[3], 0, 'payload[3]');
  c.eq(payload[4], 0, 'payload[4]');
  c.eq(payload[5], 0, 'payload[5]');
  c.eq(decodeTextInputSelectionPayload(payload), const NvTextSelection(8, 1), 'decode valid payload');
  c.eq(decodeTextInputSelectionPayload(const NvTextSelection.collapsed(0).toPayload()),
      const NvTextSelection.collapsed(0), 'decode explicit (0,0)');
  c.eq(decodeTextInputSelectionPayload(const <int>[0, 0, 0, 0, 0, 0]), null, 'decode absent sentinel -> null');
  c.eq(decodeTextInputSelectionPayload(const <int>[1, 2]), null, 'decode short -> null');
  c.eq(decodeTextInputSelectionPayload(null), null, 'decode null -> null');

  final batch = EventBatch.encode(<RuntimeEvent>[
    RuntimeEvent.tableText(
      TextInputTable.key,
      TextInputTable.eventChange,
      s,
      nodeId: 2,
      payload: const NvTextSelection(5, 5).toPayload(),
    ),
    RuntimeEvent.table(
      TextInputTable.key,
      TextInputTable.eventSelectionChange,
      nodeId: 2,
      payload: const NvTextSelection(8, 1).toPayload(),
    ),
  ]);
  final decodedEvents = EventBatch.fromWireBytes(batch.toWireBytes()).decodeEvents();
  c.eq(decodedEvents.length, 2, 'wire batch count');
  c.eq(decodedEvents[0].event, TextInputTable.eventChange, 'wire change event');
  c.eq(decodedEvents[0].text, s, 'wire change text');
  c.eq(decodeTextInputSelectionPayload(decodedEvents[0].rawPayload), const NvTextSelection(5, 5),
      'wire change selection payload');
  c.eq(decodedEvents[1].event, TextInputTable.eventSelectionChange, 'wire selectionChange event');
  c.eq(decodeTextInputSelectionPayload(decodedEvents[1].rawPayload), const NvTextSelection(8, 1),
      'wire selectionChange payload');

  // NvControlledSelection: selectionGen sync, host-owned 0, echo suppression, IME suppression & deferral, u32 wrap.
  final tracker = NvControlledSelection();
  c.eq(tracker.appPublished(const NvTextSelection(2, 8), s, selectionGen: 0), null, 'gen 0 is host-owned');
  c.eq(tracker.lastSelectionGen, 0, 'gen stays 0');

  // Non-zero gen applies clamped selection and establishes echo baseline.
  c.eq(tracker.appPublished(const NvTextSelection(2, 8), s, selectionGen: 1), const NvTextSelection(1, 8),
      'gen 1 applies & clamps mid-emoji');
  c.eq(tracker.lastSelectionGen, 1, 'lastSelectionGen == 1');
  c.eq(tracker.userSelectionChanged(const NvTextSelection(1, 8)), false, 'echo suppressed after controlled apply');

  // Same selectionGen does not re-apply.
  c.eq(tracker.appPublished(const NvTextSelection(0, 0), s, selectionGen: 1), null, 'unchanged gen 1 no-op');

  // Genuine user caret move emits once, duplicate suppressed.
  c.eq(tracker.userSelectionChanged(const NvTextSelection.collapsed(5)), true, 'user caret move emits');
  c.eq(tracker.userSelectionChanged(const NvTextSelection.collapsed(5)), false, 'duplicate user move suppressed');

  // IME composition suppresses user selection events.
  c.eq(tracker.userSelectionChanged(const NvTextSelection.collapsed(9), composing: true), false,
      'composing suppresses selection change');
  c.eq(tracker.lastSelection, const NvTextSelection.collapsed(5), 'composing does not overwrite lastSelection');

  // Deferred selection during IME replays on cancel.
  tracker.deferAppSelection(const NvTextSelection(8, 1), selectionGen: 2);
  c.eq(tracker.hasPendingPublish, true, 'pending selection set');
  c.eq(tracker.lastSelectionGen, 1, 'gen not advanced while composing');
  c.eq(tracker.replayPendingPublish(s), const NvTextSelection(8, 1), 'replay applies deferred gen 2');
  c.eq(tracker.lastSelectionGen, 2, 'gen advanced to 2');
  c.eq(tracker.hasPendingPublish, false, 'pending cleared');
  c.eq(tracker.userSelectionChanged(const NvTextSelection(8, 1)), false, 'echo suppressed after replay');

  // Transition back to host-owned (0) then programmatic again + 32-bit wraparound (0xFFFFFFFF -> 0 -> 1).
  c.eq(tracker.appPublished(const NvTextSelection(0, 0), s, selectionGen: 0xFFFFFFFF), const NvTextSelection(0, 0),
      'u32 max gen applies');
  c.eq(tracker.lastSelectionGen, 0xFFFFFFFF, 'lastSelectionGen max u32');
  c.eq(tracker.appPublished(const NvTextSelection(1, 5), s, selectionGen: 0), null, 'wrap to 0 host-owned');
  c.eq(tracker.lastSelectionGen, 0, 'lastSelectionGen reset to 0');
  c.eq(tracker.appPublished(const NvTextSelection(1, 5), s, selectionGen: 1), const NvTextSelection(1, 5),
      're-entering gen 1 applies');

  // recordSelection updates echo baseline (used after Change inline payload or host text clamp).
  tracker.recordSelection(const NvTextSelection.collapsed(9));
  c.eq(tracker.userSelectionChanged(const NvTextSelection.collapsed(9)), false, 'recorded selection suppresses echo');
  tracker.reset();
  c.eq(tracker.lastSelectionGen, 0, 'reset gen');
  c.eq(tracker.lastSelection, null, 'reset selection');

  // IME commit consumes a deferred gen: the next frame carrying the same gen must not yank the caret.
  const committed = 'helloworld';
  final ime = NvControlledSelection();
  ime.consumePendingGenOnUserEdit();
  c.eq(ime.lastSelectionGen, 0, 'consume without pending keeps gen 0');
  ime.deferAppSelection(const NvTextSelection.collapsed(1), selectionGen: 1);
  c.eq(ime.hasPendingPublish, true, 'gen 1 deferred during IME');
  c.eq(ime.lastSelectionGen, 0, 'deferred gen not yet applied');
  ime.consumePendingGenOnUserEdit();
  c.eq(ime.hasPendingPublish, false, 'IME commit drops pending selection');
  c.eq(ime.lastSelectionGen, 1, 'IME commit marks deferred gen consumed');
  c.eq(ime.replayPendingPublish(committed), null, 'consumed gen does not replay');
  c.eq(ime.appPublished(const NvTextSelection.collapsed(1), committed, selectionGen: 1), null,
      'next frame with same gen does not yank caret');
  c.eq(ime.appPublished(const NvTextSelection(2, 7), committed, selectionGen: 2), const NvTextSelection(2, 7),
      'fresh gen after commit applies');
  ime.deferAppSelection(const NvTextSelection.collapsed(3), selectionGen: 2);
  c.eq(ime.hasPendingPublish, false, 'deferring the already-applied gen is a no-op');

  // Reverting selectionGen back to already-applied gen during IME drops stale deferred selection.
  ime.deferAppSelection(const NvTextSelection.collapsed(4), selectionGen: 4);
  c.eq(ime.hasPendingPublish, true, 'gen 4 deferred');
  ime.deferAppSelection(const NvTextSelection.collapsed(2), selectionGen: 2);
  c.eq(ime.hasPendingPublish, false, 'reverting to applied gen 2 clears stale deferred selection');

  // selectionGen == 0 during IME hands selection back to the host immediately.
  ime.deferAppSelection(const NvTextSelection.collapsed(4), selectionGen: 3);
  c.eq(ime.hasPendingPublish, true, 'gen 3 deferred');
  ime.deferAppSelection(const NvTextSelection.collapsed(0), selectionGen: 0);
  c.eq(ime.hasPendingPublish, false, 'gen 0 during IME drops pending');
  c.eq(ime.lastSelectionGen, 0, 'gen 0 during IME resets lastSelectionGen');
  c.eq(ime.replayPendingPublish(committed), null, 'nothing replays after gen 0');
  ime.consumePendingGenOnUserEdit();
  c.eq(ime.lastSelectionGen, 0, 'commit after gen 0 stays host-owned');
  c.eq(ime.appPublished(const NvTextSelection.collapsed(2), committed, selectionGen: 2), const NvTextSelection.collapsed(2),
      'gen 2 re-arms after host-owned reset');
  ime.deferAppSelection(const NvTextSelection.collapsed(5), selectionGen: 0x1FFFFFFFF);
  c.eq(ime.hasPendingPublish, true, 'deferred gen masks to u32');
  ime.consumePendingGenOnUserEdit();
  c.eq(ime.lastSelectionGen, 0xFFFFFFFF, 'consumed gen is u32-masked');

  // ConversationContext roundtrip, corruption rejection, and password suppression.
  c.eq(
    TextInputTable.conversationContextResourceKind,
    constId('nv.res.conversation_context'),
    'conversationContextResourceKind',
  );
  const mailCtx = NvConversationContext(
    kind: NvConversationKind.mail,
    flags: nvTextInputConversationFlagResponseHasCustomSignature,
    threadId: 'mail-42',
    responseSubject: 'Re: Roadmap',
    selfIdentifiers: <String>['me@example.com'],
    primaryRecipientIdentifiers: <String>['sam@example.com'],
    secondaryRecipientIdentifiers: <String>['cc@example.com'],
    participants: <NvConversationParticipant>[
      NvConversationParticipant(id: 'me@example.com', displayName: 'Alex Rivera'),
      NvConversationParticipant(id: 'sam@example.com', displayName: 'Samira 日本語 🌅'),
    ],
    entries: <NvConversationEntry>[
      NvConversationEntry(
        entryId: 'e-1',
        senderId: 'sam@example.com',
        text: 'Benchmarks look great! 🚀',
        sentAtUnixMsLo: 0x12345678,
        sentAtUnixMsHi: 0x00000196,
        replyThreadId: 'sub-1',
        primaryRecipientIds: <String>['me@example.com'],
      ),
    ],
  );
  final convWire = encodeConversationContext(mailCtx);
  c.ok(convWire != null, 'encodeConversationContext succeeds');
  final decodedConv = decodeConversationContext(convWire!);
  c.ok(decodedConv != null, 'decodeConversationContext succeeds');
  c.eq(decodedConv!.kind, NvConversationKind.mail, 'conv kind');
  c.eq(decodedConv.isJunk, false, 'conv isJunk');
  c.eq(decodedConv.responseHasCustomSignature, true, 'conv custom signature');
  c.eq(decodedConv.threadId, 'mail-42', 'conv threadId');
  c.eq(decodedConv.responseSubject, 'Re: Roadmap', 'conv subject');
  c.eq(decodedConv.participants.length, 2, 'conv participants count');
  c.eq(decodedConv.entries.length, 1, 'conv entries count');
  c.eq(decodedConv.entries.first.replyThreadId, 'sub-1', 'conv replyThreadId');
  c.ok(resolveConversationContext(convWire, secure: false) != null, 'resolve non-secure');
  c.eq(resolveConversationContext(convWire, secure: true), null, 'suppress on secure');
  final tamperedConv = Uint8List.fromList(convWire);
  tamperedConv[0] ^= 1;
  c.eq(decodeConversationContext(tamperedConv), null, 'reject tampered conv hash');
  c.eq(decodeConversationContext(convWire.sublist(0, convWire.length - 4)), null,
      'reject truncated conv');
}
