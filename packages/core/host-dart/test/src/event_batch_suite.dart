import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void _expectErr(Check c, EventBatchErrorKind kind, void Function() body, String what) {
  final e = c.throwsA<EventBatchException>(body, what);
  if (e != null) {
    c.eq(e.kind, kind, '$what kind');
  }
}

void runEventBatch(Check c) {
  final tsBig = const Key64(0x12345678, 0xABCDEF01); // > 2^53 for dart2js safety
  final customTable = Key64.of('app.slider');

  final events = <RuntimeEvent>[
    const RuntimeEvent.press(10, 12.5, 34.25, timestampUs: 100),
    const RuntimeEvent.contextMenu(11, 1.0, 2.0, timestampUs: 101),
    const RuntimeEvent.focus(12, focused: true, timestampUs: 102),
    const RuntimeEvent.focus(12, focused: false, timestampUs: 103),
    RuntimeEvent.pointer(
      NvInteractionEvent.pointerDown,
      13,
      50.5,
      60.5,
      pointerId: 7,
      button: 2,
      pointerButtons: 5,
      pointerType: 2,
      modifiers: nvEventFlagModShift | nvEventFlagModMeta,
      capture: true,
      timestampUs: 104,
    ),
    const RuntimeEvent.wheel(14, -3.5, 4.5, modifiers: nvEventFlagModCtrl, timestampUs: 105),
    // Inline key (<= 16 B UTF-8) with BOM and physical code in arena.
    RuntimeEvent.key(
      NvInteractionEvent.keyDown,
      15,
      '\uFEFFEnter',
      'Enter',
      modifiers: nvEventFlagModAlt | nvEventFlagModRepeat,
      keyCode: 13,
      composing: true,
      timestampUs: 106,
    ),
    // Exact 16-byte UTF-8 inline key boundary.
    RuntimeEvent.key(NvInteractionEvent.keyUp, 15, '0123456789abcdef', '', keyCode: 65, timestampUs: 107),
    // Long key (> 16 B UTF-8) -> KEY_SPLIT_BYTES in arena.
    RuntimeEvent.key(
      NvInteractionEvent.keyDown,
      15,
      'DeadCircumflexKey123',
      'BracketLeft',
      keyCode: 219,
      timestampUs: 108,
    ),
    RuntimeEvent.tableText(customTable, 0, '\uFEFFhéllo 🚀', nodeId: 16, timestampUs: 109),
    RuntimeEvent.tableText(customTable, 1, 'done', nodeId: 16, timestampUs: 110),
    RuntimeEvent.tableText(customTable, 3, '漢', nodeId: 16, timestampUs: 111),
    RuntimeEvent.scroll(17, 10.0, 20.5, 300.0, 900.0, timestampUs: 112),
    const RuntimeEvent.layout(18, 4.0, 8.0, 120.0, 48.0, timestampUs: 113),
    const RuntimeEvent.custom(1, 'props', value: {'n': 2, 'ok': true, 'ratio': 0.5}, timestampUs: 114),
    RuntimeEvent.custom(1, 'malformed', data: Uint8List.fromList([0xFF]), timestampUs: 115),
    const RuntimeEvent.custom(
      1,
      'close',
      flags: nvEventFlagNoBubble | nvEventFlagUtf8Bytes,
      timestampUs: 116,
    ),
    RuntimeEvent.table(
      customTable,
      3,
      surfaceId: 9,
      nodeId: 20,
      flags: nvEventFlagModShift | nvEventFlagUtf8Bytes | nvEventFlagCustomNamed,
      payload: const [11, 22, 33, 44, 55, 66],
      data: Uint8List.fromList([1, 2, 3]),
      timestamp: tsBig,
    ),
    RuntimeEvent.tableText(
      customTable,
      4,
      'status: café 🚀',
      surfaceId: 9,
      nodeId: 21,
      flags: nvEventFlagNoBubble | nvEventFlagModCtrl | nvEventFlagCustomNamed,
      payload: const [101, 202, 303, 404, 505, 606],
      timestamp: tsBig,
    ),
    RuntimeEvent.tableText(
      nvTableScroll,
      0,
      'built-in café',
      surfaceId: 9,
      nodeId: 22,
      flags: nvEventFlagModShift,
      payload: const [1, 2, 3, 4, 5, 6],
      timestamp: tsBig,
    ),
    RuntimeEvent.table(
      nvTableInteraction,
      0,
      surfaceId: 9,
      nodeId: 23,
      flags: nvEventFlagModAlt,
      payload: const [10, 20, 30, 40, 50, 60],
      data: Uint8List.fromList([0xAA, 0xBB]),
      timestamp: tsBig,
    ),
    RuntimeEvent.tableText(
      customTable,
      6,
      '',
      surfaceId: 9,
      nodeId: 24,
      flags: nvEventFlagModAlt,
      payload: const [7, 8, 9, 10, 11, 12],
      timestamp: tsBig,
    ),
    RuntimeEvent.scrollSnap(25, 320.0, 0.0, 960.0, 200.0, itemIndexPlusOne: 3, timestampUs: 117),
  ];

  final batch = EventBatch.encode(events, defaultSurfaceId: 4);
  c.eq(batch.eventCount, events.length, 'encoded event count');
  c.eq(batch.records.length, events.length * nvEventSize, '64 bytes per event');

  // Wire round-trip (`NV0V` v2).
  final wire = batch.toWireBytes();
  c.eq(wire.length, nvEventWireHeaderSize + batch.records.length + batch.bytes.length, 'wire length');
  final h = ByteData.sublistView(wire);
  c.eq(h.getUint32(0, Endian.little), nvEventWireMagic, 'wire magic NV0V');
  c.eq(h.getUint16(4, Endian.little), nvEventWireVersion, 'wire version 2');
  c.eq(h.getUint32(6, Endian.little), events.length, 'wire count');
  c.eq(h.getUint32(10, Endian.little), batch.bytes.length, 'wire bytesLen');

  final decoded = EventBatch.fromWireBytes(wire).decodeEvents();
  c.eq(decoded.length, events.length, 'decoded count');

  // Press / contextMenu / focus / blur.
  c.eq(decoded[0].interaction, NvInteractionEvent.press, 'press enum');
  c.eq((decoded[0].surfaceId, decoded[0].nodeId, decoded[0].x, decoded[0].y), (4, 10, 12.5, 34.25), 'press fields');
  c.eq(decoded[1].interaction, NvInteractionEvent.contextMenu, 'contextMenu enum');
  c.eq(decoded[2].interaction, NvInteractionEvent.focus, 'focus enum');
  c.eq(decoded[3].interaction, NvInteractionEvent.blur, 'blur enum');

  // Pointer.
  final ptr = decoded[4];
  c.eq(ptr.interaction, NvInteractionEvent.pointerDown, 'pointerDown');
  c.eq(
    (ptr.x, ptr.y, ptr.pointerId, ptr.pointerButton, ptr.pointerButtons, ptr.pointerType, ptr.isCapture),
    (50.5, 60.5, 7, 2, 5, 2, true),
    'pointer fields',
  );
  c.eq(ptr.modifiers, nvEventFlagModShift | nvEventFlagModMeta, 'pointer modifiers');

  // Wheel.
  c.eq(decoded[5].interaction, NvInteractionEvent.wheel, 'wheel');
  c.eq((decoded[5].x, decoded[5].y, decoded[5].modifiers), (-3.5, 4.5, nvEventFlagModCtrl), 'wheel fields');

  // Keys: inline (<= 16 B), exact 16 B, and split (> 16 B).
  final kInline = decoded[6];
  c.that((kInline.flags & nvEventFlagInlineKeyUtf8) != 0, 'inline key flag');
  c.eq((kInline.key, kInline.code, kInline.keyCode, kInline.isComposing), ('\uFEFFEnter', 'Enter', 13, true), 'inline key');
  c.eq(kInline.text, '', 'inline key code never leaks into text');
  final k16 = decoded[7];
  c.that((k16.flags & nvEventFlagInlineKeyUtf8) != 0 && (k16.flags & nvEventFlagUtf8Bytes) == 0, '16 B inline key, empty code');
  c.eq((k16.key, k16.code), ('0123456789abcdef', ''), '16 B key exact');
  final kSplit = decoded[8];
  c.that((kSplit.flags & nvEventFlagKeySplitBytes) != 0, 'split key flag');
  c.eq((kSplit.key, kSplit.code, kSplit.keyCode), ('DeadCircumflexKey123', 'BracketLeft', 219), 'split key');

  // Table UTF-8 text events.
  c.eq((decoded[9].table, decoded[9].event), (customTable, 0), 'tableText 0');
  c.eq(decoded[9].text, '\uFEFFhéllo 🚀', 'tableText preserves BOM + emoji');
  c.eq((decoded[10].table, decoded[10].event, decoded[10].text), (customTable, 1, 'done'), 'tableText 1');
  c.eq((decoded[11].table, decoded[11].event, decoded[11].text), (customTable, 3, '漢'), 'tableText 3');

  // Scroll + Layout.
  c.eq(decoded[12].scrollEvent, NvScrollEvent.scroll, 'scroll');
  c.eq((decoded[12].x, decoded[12].y, decoded[12].width, decoded[12].height), (10.0, 20.5, 300.0, 900.0), 'scroll fields');
  c.eq(decoded[13].layoutEvent, NvLayoutEvent.layout, 'layout');
  c.eq((decoded[13].x, decoded[13].y, decoded[13].width, decoded[13].height), (4.0, 8.0, 120.0, 48.0), 'layout fields');

  // Custom: valid NvBinValue and invalid NvBinValue (`[0xFF]`).
  c.that(decoded[14].isCustom && decoded[14].bubbles && decoded[14].name == 'props', 'custom props');
  c.eq((decoded[14].value as Map<String, Object?>)['n'], 2, 'custom BinValue decoded');
  c.that(decoded[15].isCustom && decoded[15].bubbles && decoded[15].name == 'malformed', 'custom malformed');
  c.eq(decoded[15].value, null, 'invalid BinValue yields null value');
  c.eq(decoded[15].data?.toList().join(','), '255', 'invalid BinValue raw bytes preserved');
  c.that(
    decoded[16].isCustom &&
        !decoded[16].bubbles &&
        decoded[16].name == 'close' &&
        decoded[16].flags == (nvEventFlagNoBubble | nvEventFlagCustomNamed) &&
        events[16].flags == (nvEventFlagNoBubble | nvEventFlagCustomNamed),
    'non-bubbling custom event preserves NO_BUBBLE and strips internal framing bits',
  );

  // Generic table event + exact 64-bit timestamp.
  final gen = decoded[17];
  c.eq((gen.table, gen.event, gen.surfaceId, gen.nodeId), (customTable, 3, 9, 20), 'generic table event');
  c.eq(gen.flags, nvEventFlagModShift, 'generic table event strips internal framing bits');
  c.eq(gen.timestamp, tsBig, '64-bit timestamp exact above 2^53');
  c.eq(gen.rawPayload?.join(','), '11,22,33,44,55,66', 'raw payload preserved');
  c.eq(gen.data?.join(','), '1,2,3', 'generic data preserved');
  c.that(!gen.hasUtf8Text, 'raw binary table event hasUtf8Text == false');

  final genText = decoded[18];
  c.eq((genText.table, genText.event, genText.surfaceId, genText.nodeId), (customTable, 4, 9, 21), 'generic tableText');
  c.eq(
    genText.flags,
    nvEventFlagNoBubble | nvEventFlagModCtrl | nvEventFlagUtf8Bytes,
    'tableText preserves caller flags + sets UTF8_BYTES',
  );
  c.that(genText.hasUtf8Text && !genText.bubbles, 'tableText hasUtf8Text & non-bubbling');
  c.eq(genText.rawPayload?.join(','), '101,202,303,404,505,606', 'tableText 6 words preserved');
  c.eq(genText.text, 'status: café 🚀', 'tableText UTF-8 round-trip');

  // Built-in table keys via RuntimeEvent.tableText / RuntimeEvent.table preserve all 6 payload words + text/bytes!
  final builtinText = decoded[19];
  c.eq((builtinText.table, builtinText.event, builtinText.surfaceId, builtinText.nodeId),
      (nvTableScroll, 0, 9, 22), 'tableText on nvTableScroll');
  c.eq(builtinText.flags, nvEventFlagModShift | nvEventFlagUtf8Bytes, 'tableText on built-in table flags');
  c.that(builtinText.hasUtf8Text, 'tableText on built-in table hasUtf8Text');
  c.eq(builtinText.rawPayload?.join(','), '1,2,3,4,5,6', 'tableText on nvTableScroll preserves all 6 words');
  c.eq(builtinText.text, 'built-in café', 'tableText on nvTableScroll preserves UTF-8 bytes');

  final builtinRaw = decoded[20];
  c.eq((builtinRaw.table, builtinRaw.event, builtinRaw.surfaceId, builtinRaw.nodeId),
      (nvTableInteraction, 0, 9, 23), 'table on nvTableInteraction');
  c.eq(builtinRaw.flags, nvEventFlagModAlt, 'table on built-in table flags');
  c.eq(builtinRaw.rawPayload?.join(','), '10,20,30,40,50,60', 'table on nvTableInteraction preserves all 6 words');
  c.eq(builtinRaw.data?.join(','), '170,187', 'table on nvTableInteraction preserves raw bytes');

  // Empty-string tableText sets UTF8_BYTES, bytesLen == 0, text == ''.
  final emptyText = decoded[21];
  final emptyRecView = ByteData.sublistView(batch.records, 21 * nvEventSize, 22 * nvEventSize);
  c.eq(emptyRecView.getUint32(60, Endian.little), 0, 'empty tableText bytesLen == 0');
  c.eq(emptyText.flags, nvEventFlagModAlt | nvEventFlagUtf8Bytes, 'empty tableText sets UTF8_BYTES');
  c.that(emptyText.hasUtf8Text && emptyText.text == '' && emptyText.data == null, 'empty tableText text == ""');
  c.eq(emptyText.rawPayload?.join(','), '7,8,9,10,11,12', 'empty tableText preserves all 6 words');

  // Scroll snap.
  final snap = decoded[22];
  c.eq(snap.scrollEvent, NvScrollEvent.snap, 'scrollSnap enum');
  c.eq((snap.nodeId, snap.x, snap.y, snap.width, snap.height, snap.scrollSnapIndex),
      (25, 320.0, 0.0, 960.0, 200.0, 2), 'scrollSnap fields + itemIndex');

  // Shared item-level scroll-snap solver: Always barrier, Proximity miss, RTL flip.
  const cards = <NvItemSnapSpan>[
    (start: 0.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 0),
    (start: 220.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.always, index: 1),
    (start: 440.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 2),
    (start: 660.0, extent: 200.0, align: NvScrollSnapAlign.center, stop: NvScrollSnapStop.normal, index: 3),
  ];
  final alwaysRes = nvResolveItemSnapAxis(
    const NvItemSnapAxisParams(
      currentOffset: 0.0, projectedOffset: 560.0, velocity: 1200.0, viewport: 300.0,
      minOffset: 0.0, maxOffset: 560.0, strictness: NvScrollSnapStrictness.mandatory,
    ),
    (emit) => cards.forEach(emit),
  );
  c.that(alwaysRes != null && alwaysRes.itemIndex == 1 && (alwaysRes.offset - 170.0).abs() < 0.01,
      'nvResolveItemSnapAxis Always barrier stops at card 1');
  final proxRes = nvResolveItemSnapAxis(
    const NvItemSnapAxisParams(
      currentOffset: 280.0, projectedOffset: 280.0, velocity: 0.0, viewport: 300.0,
      minOffset: 0.0, maxOffset: 560.0, strictness: NvScrollSnapStrictness.proximity,
    ),
    (emit) => cards.forEach(emit),
  );
  c.eq(proxRes, null, 'nvResolveItemSnapAxis Proximity misses midpoint');
  final rtlOff = nvItemSnapOffset(
    itemStart: 200.0, itemExtent: 100.0, align: NvScrollSnapAlign.start,
    viewport: 300.0, minOffset: 0.0, maxOffset: 500.0, padStart: 0.0, padEnd: 20.0, isRtl: true,
  );
  c.that(rtlOff != null && (rtlOff - 20.0).abs() < 0.01, 'nvItemSnapOffset RTL flips Start to End');

  // Scroll prepare.
  final prepDec = EventBatch.fromWireBytes(
    EventBatch.encode([RuntimeEvent.scrollPrepare(25, 0.0, 600.0, 400.0, 900.0, timestampUs: 118)]).toWireBytes(),
  ).decodeEvents();
  c.eq(prepDec.length, 1, 'scrollPrepare count');
  c.eq(prepDec[0].scrollEvent, NvScrollEvent.prepare, 'scrollPrepare enum');
  c.eq((prepDec[0].nodeId, prepDec[0].x, prepDec[0].y, prepDec[0].width, prepDec[0].height), (25, 0.0, 600.0, 400.0, 900.0), 'scrollPrepare fields');

  c.throwsA<BinCodecException>(
    () => EventBatch.encode([RuntimeEvent.tableText(customTable, 5, '\uD800')]),
    'lone surrogate tableText',
  );

  // Empty batch round-trip.
  c.eq(EventBatch.fromWireBytes(EventBatch.empty.toWireBytes()).decodeEvents().length, 0, 'empty wire round-trip');

  // Lone surrogate rejected on encode.
  c.throwsA<BinCodecException>(() => EventBatch.encode([RuntimeEvent.tableText(customTable, 0, '\uD800', nodeId: 1)]), 'lone surrogate text');
  c.throwsA<BinCodecException>(() => EventBatch.encode([RuntimeEvent.key(NvInteractionEvent.keyDown, 1, '\uD800', '')]), 'lone surrogate key');

  // Wire / validation error cases.
  _expectErr(c, EventBatchErrorKind.truncated, () => EventBatch.fromWireBytes(Uint8List(10)), 'truncated header');
  final badMagic = Uint8List.fromList(wire)..[0] = 0x58;
  _expectErr(c, EventBatchErrorKind.invalidMagic, () => EventBatch.fromWireBytes(badMagic), 'bad magic');
  final badVer = Uint8List.fromList(wire)..[4] = 1;
  _expectErr(c, EventBatchErrorKind.unsupportedVersion, () => EventBatch.fromWireBytes(badVer), 'v1 rejected');
  _expectErr(c, EventBatchErrorKind.truncated, () => EventBatch.fromWireBytes(Uint8List.sublistView(wire, 0, wire.length - 1)), 'truncated body');
  final trailing = Uint8List(wire.length + 1)..setRange(0, wire.length, wire);
  _expectErr(c, EventBatchErrorKind.trailingBytes, () => EventBatch.fromWireBytes(trailing), 'trailing byte');

  // Record-level validation failures.
  Uint8List oneRecord({int flags = 0, int p0 = 0, int p1 = 0, int off = 0, int len = 0, List<int> inline = const []}) {
    final rec = Uint8List(nvEventSize);
    final v = ByteData.sublistView(rec);
    v
      ..setUint32(28, flags, Endian.little)
      ..setUint32(32, p0, Endian.little)
      ..setUint32(36, p1, Endian.little)
      ..setUint32(56, off, Endian.little)
      ..setUint32(60, len, Endian.little);
    rec.setRange(40, 40 + inline.length, inline);
    return rec;
  }

  _expectErr(c, EventBatchErrorKind.spanOutOfBounds, () => EventBatch.validateRaw(oneRecord(off: 1, len: 2), Uint8List(2)), 'span oob');
  _expectErr(
      c, EventBatchErrorKind.spanOutOfBounds, () => EventBatch.validateRaw(oneRecord(off: 0xFFFFFFFF, len: 1), Uint8List(4)), 'span wrap');
  _expectErr(
      c,
      EventBatchErrorKind.conflictingFlags,
      () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagInlineKeyUtf8 | nvEventFlagKeySplitBytes), Uint8List(0)),
      'inline+split conflict');
  _expectErr(
      c,
      EventBatchErrorKind.conflictingFlags,
      () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagCustomNamed | nvEventFlagInlineKeyUtf8), Uint8List(0)),
      'custom+inline conflict');
  _expectErr(
      c, EventBatchErrorKind.invalidUtf8, () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagUtf8Bytes, len: 1), Uint8List.fromList([0xFF])), 'bad utf8 bytes');
  _expectErr(
      c, EventBatchErrorKind.invalidInlineKeyLen, () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagInlineKeyUtf8, p1: 17), Uint8List(0)), 'inline key len 17');
  _expectErr(
      c,
      EventBatchErrorKind.invalidUtf8,
      () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagInlineKeyUtf8, p1: 2, inline: [0xC0, 0xAF]), Uint8List(0)),
      'bad inline key utf8');
  _expectErr(
      c, EventBatchErrorKind.invalidSplitKeyLen, () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagKeySplitBytes, p1: 3, len: 2), Uint8List.fromList([65, 66])), 'split key len > len');
  _expectErr(
      c, EventBatchErrorKind.invalidCustomNameLen, () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagCustomNamed, p0: 5, len: 2), Uint8List.fromList([65, 66])), 'custom name len > len');
  _expectErr(
      c, EventBatchErrorKind.invalidUtf8, () => EventBatch.validateRaw(oneRecord(flags: nvEventFlagCustomNamed, p0: 1, len: 1), Uint8List.fromList([0xFF])), 'bad custom name utf8');

  // Non-canonical index-0 handles (`0x01000000`) canonicalize to `0`, and `CUSTOM_NAMED | UTF8_BYTES`
  // keeps `text == ''`.
  final canonRec = oneRecord(flags: nvEventFlagCustomNamed | nvEventFlagUtf8Bytes, p0: 4, len: 8);
  ByteData.sublistView(canonRec)
    ..setUint32(16, 0x01000000, Endian.little)
    ..setUint32(20, 0x01000000, Endian.little);
  final canonEv = EventBatch.validateAndDecode(canonRec, Uint8List.fromList('pingdata'.codeUnits)).single;
  c.eq((canonEv.surfaceId, canonEv.nodeId), (0, 0), 'non-canonical 0x01000000 handles canonicalize to 0');
  c.eq((canonEv.text, canonEv.name), ('', 'ping'), 'CUSTOM_NAMED | UTF8_BYTES never leaks into text');
  final encCanon = EventBatch.encode([const RuntimeEvent.press(0x01000000, 0, 0, surfaceId: 0x01000000)]).decodeEvents().single;
  c.eq((encCanon.surfaceId, encCanon.nodeId), (0, 0), 'encode canonicalizes index-0 handles');

  // `RuntimeEvent.custom` clamps `flags` to unsigned 32-bit (matching wire u32 & TS `>>> 0`)
  // even when callers pass negative / `~0` or >32-bit values — test both `const` folding
  // and non-`const` runtime inputs so dart2js exercises runtime constructor codegen too.
  const expectedAll32 =
      (0xFFFFFFFF & ~(nvEventFlagUtf8Bytes | nvEventFlagInlineKeyUtf8 | nvEventFlagKeySplitBytes)) |
          nvEventFlagCustomNamed;
  int rtVal(int v) => v;
  final rtNegOne = rtVal(-1);
  final rtBitNotZero = rtVal(~0);
  final rtHighBits = rtVal(0x100000000) + nvEventFlagNoBubble + nvEventFlagUtf8Bytes;
  for (final (label, ev, expected) in [
    ('const ~0', const RuntimeEvent.custom(1, 'clamped', flags: ~0), expectedAll32),
    ('const -1', const RuntimeEvent.custom(1, 'clamped', flags: -1), expectedAll32),
    (
      'const high-bits',
      const RuntimeEvent.custom(1, 'clamped', flags: 0x100000000 | nvEventFlagNoBubble | nvEventFlagUtf8Bytes),
      nvEventFlagNoBubble | nvEventFlagCustomNamed,
    ),
    ('runtime ~0', RuntimeEvent.custom(1, 'clamped', flags: rtBitNotZero), expectedAll32),
    ('runtime -1', RuntimeEvent.custom(1, 'clamped', flags: rtNegOne), expectedAll32),
    (
      'runtime high-bits',
      RuntimeEvent.custom(1, 'clamped', flags: rtHighBits),
      nvEventFlagNoBubble | nvEventFlagCustomNamed,
    ),
  ]) {
    c.that(ev.flags >= 0 && ev.flags <= 0xFFFFFFFF, 'custom flags ($label) stays unsigned 32-bit');
    c.eq(ev.flags, expected, 'custom flags ($label) clamped and internal framing stripped');
    c.that(ev.isCustom && !ev.bubbles, 'custom flags ($label) keeps CUSTOM_NAMED and NO_BUBBLE');
    final rt = EventBatch.fromWireBytes(EventBatch.encode([ev]).toWireBytes()).decodeEvents().single;
    c.eq(rt.flags, ev.flags, 'custom flags ($label) matches wire-decoded u32 flags');
  }
  _runPointerRecords(c);
  _runScrubRecords(c);
  _runTrackpadRecords(c);
}

/// `isPrimary`, `RAW_POINTER` samples, `POINTER_EXT` records and the capture kinds round-trip.
void _runPointerRecords(Check c) {
  const ext = PointerExt(pressure: 0.5, tiltX: 30, twist: 90, width: 4, height: 6);
  final events = [
    RuntimeEvent.pointer(NvInteractionEvent.pointerDown, 3, 1, 2,
        pointerId: 9, pointerType: nvPointerTypeTouch, isPrimary: true, pointerExt: ext),
    RuntimeEvent.pointerRaw(NvInteractionEvent.pointerMove, 5, 6,
        pointerId: 4, pointerButtons: 1, pointerType: nvPointerTypePen,
        pointerExt: const PointerExt(pressure: 2, tiltY: double.nan)),
    RuntimeEvent.pointerRaw(NvInteractionEvent.pointerCancel, 0, 0, pointerId: nvPointerIdAll),
    RuntimeEvent.pointer(NvInteractionEvent.gotPointerCapture, 3, 1, 2, pointerId: 9, isPrimary: true),
    RuntimeEvent.pointer(NvInteractionEvent.lostPointerCapture, 3, 1, 2, pointerId: 9),
  ];
  final batch = EventBatch.encode(events, defaultSurfaceId: 1);
  final view = ByteData.sublistView(batch.records);
  c.eq(view.getUint32(44, Endian.little) & nvPointerPrimaryBit, nvPointerPrimaryBit, 'isPrimary is word3 bit 24');
  c.eq(view.getUint32(nvEventSize + 20, Endian.little), 0, 'raw sample is untargeted');
  final rt = EventBatch.fromWireBytes(batch.toWireBytes()).decodeEvents();
  c.that(rt[0].isPrimary && !rt[0].isRawPointer, 'targeted primary touch');
  c.eq(rt[0].pointerType, nvPointerTypeTouch, 'touch type');
  c.eq(rt[0].pointerExt, ext, 'ext record round-trips');
  c.that(rt[1].isRawPointer && !rt[1].isPrimary, 'raw sample: the core decides isPrimary');
  c.eq(rt[1].pointerExt, const PointerExt(pressure: 1), 'out-of-range ext values are clamped / zeroed');
  c.eq(rt[1].pointerButtons, 1, 'raw buttons');
  c.eq(rt[2].pointerId, nvPointerIdAll, 'cancel-all id');
  c.that(rt[2].pointerExt == null && (rt[2].flags & nvEventFlagPointerExt) == 0, 'no ext without a record');
  c.eq(rt[3].interaction, NvInteractionEvent.gotPointerCapture, 'got capture kind');
  c.that(rt[3].isPrimary && rt[3].pointerId == 9, 'got capture pointer fields');
  c.eq(rt[4].interaction, NvInteractionEvent.lostPointerCapture, 'lost capture kind');
}

/// Scrub samples name a node or, without one, a host-owned row in `payload[4]`.
void _runScrubRecords(Check c) {
  RuntimeEvent scrub(int node, int row) => RuntimeEvent.pointerScrub(NvInteractionEvent.pointerMove, 5, 6,
      pointerId: 4, pointerType: nvPointerTypeTouch, nodeId: node, hostRow: row);
  final rt = EventBatch.fromWireBytes(
          EventBatch.encode([scrub(7, 0), scrub(0, 9), scrub(7, 9)], defaultSurfaceId: 1).toWireBytes())
      .decodeEvents();
  c.that(rt.every((e) => e.isScrub && !e.isRawPointer && e.pointerId == 4), 'scrub flag and contact');
  c.eq([for (final e in rt) (e.nodeId, e.payload4)].toString(), '[(7, 0), (0, 9), (7, 0)]', 'one target per sample');
}

/// Raw trackpad `magnify` / `rotate` samples: `[x, y, delta, phase, 0, 0]`, modifiers + `RAW_POINTER`
/// only, round-trip; samples ingress would reject are never built.
void _runTrackpadRecords(Check c) {
  final events = [
    RuntimeEvent.magnifyRaw(10, 20, 1.25, NvTrackpadPhase.began, modifiers: nvEventFlagModCtrl | nvEventFlagUtf8Bytes)!,
    RuntimeEvent.rotateRaw(1, 2, -0.5, NvTrackpadPhase.ended)!,
  ];
  final batch = EventBatch.encode(events, defaultSurfaceId: 1);
  final view = ByteData.sublistView(batch.records);
  c.eq(view.getUint32(20, Endian.little), 0, 'raw trackpad sample is untargeted');
  c.eq(view.getUint32(28, Endian.little), nvEventFlagModCtrl | nvEventFlagRawPointer, 'modifiers + RAW_POINTER only');
  c.eq(view.getFloat32(40, Endian.little), 1.25, 'payload[2] = scale');
  c.eq(view.getUint32(44, Endian.little), NvTrackpadPhase.began.code, 'payload[3] = phase');
  c.eq(view.getUint32(48, Endian.little) | view.getUint32(52, Endian.little), 0, 'payload[4..6] reserved');
  final rt = EventBatch.fromWireBytes(batch.toWireBytes()).decodeEvents();
  c.that(rt[0].interaction == NvInteractionEvent.magnify && rt[0].isRawPointer, 'magnify kind');
  c.that(rt[0].x == 10 && rt[0].y == 20 && rt[0].delta == 1.25, 'magnify focal point and scale');
  c.eq(rt[0].trackpadPhase, NvTrackpadPhase.began, 'magnify phase');
  c.that(rt[1].interaction == NvInteractionEvent.rotate && rt[1].delta == -0.5, 'rotate radians');
  c.eq(rt[1].trackpadPhase, NvTrackpadPhase.ended, 'rotate phase');
  c.that(RuntimeEvent.magnifyRaw(0, 0, 0, NvTrackpadPhase.began) == null, 'zero scale rejected');
  c.that(RuntimeEvent.magnifyRaw(0, 0, -1, NvTrackpadPhase.began) == null, 'negative scale rejected');
  c.that(RuntimeEvent.rotateRaw(double.nan, 0, 0.1, NvTrackpadPhase.began) == null, 'non-finite x rejected');
  c.that(RuntimeEvent.rotateRaw(0, 0, double.infinity, NvTrackpadPhase.began) == null, 'non-finite delta rejected');
  c.that(RuntimeEvent.trackpadRaw(NvInteractionEvent.wheel, 0, 0, 1, NvTrackpadPhase.began) == null, 'non-trackpad kind rejected');
  // A hand-built targeted sample never carries a norm or extension flag onto the wire.
  final targeted = EventBatch.encode([
    RuntimeEvent(
      table: nvTableInteraction,
      event: NvInteractionEvent.rotate.code,
      surfaceId: 1,
      nodeId: 5,
      delta: 0.25,
      trackpadPhase: NvTrackpadPhase.changed,
      flags: nvEventFlagModShift | nvEventFlagTargetLocalNorm | nvEventFlagPointerExt,
    ),
  ]);
  c.eq(ByteData.sublistView(targeted.records).getUint32(28, Endian.little), nvEventFlagModShift, 'norm / ext stripped');
  c.eq(EventBatch.fromWireBytes(targeted.toWireBytes()).decodeEvents().length, 1, 'targeted sample passes ingress');

  // Paste + visibility direct-arena wire parity (matches Rust/C++/Java/Swift/TS byte-for-byte).
  final pv = EventBatch.encode([
    RuntimeEvent.paste(
      5, text: 'hi', html: '<b>x</b>',
      files: [PasteFile(name: 'a.png', mime: 'image/png', bytes: Uint8List.fromList([0x89, 0x50, 0x4E, 0x47]))],
      modifiers: nvEventFlagModCtrl | nvEventFlagUtf8Bytes, surfaceId: 1, timestampUs: 77,
    ),
    const RuntimeEvent.paste(5, text: '', truncated: true, surfaceId: 1, timestampUs: 78),
    RuntimeEvent.visibility(6, visible: true, ratio: 0.5, width: 100, height: 50, initial: true, surfaceId: 1, timestampUs: 79),
  ]);
  final pvDec = EventBatch.fromWireBytes(pv.toWireBytes()).decodeEvents();
  c.eq(pvDec.length, 3, 'paste+vis count');
  c.eq(pvDec[0].interaction, NvInteractionEvent.paste, 'paste kind');
  c.eq(pvDec[0].flags, nvEventFlagModCtrl, 'paste strips framing flags');
  c.eq(pvDec[0].rawPayload?.sublist(0, 4).join(','), '${nvPasteFlagHasText | nvPasteFlagHasHtml | nvPasteFlagHasFiles},1,2,8', 'paste words');
  final expPaste = <int>[
    0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0,
    0x68, 0x69, 0x3C, 0x62, 0x3E, 0x78, 0x3C, 0x2F, 0x62, 0x3E,
    5, 0, 0, 0, 9, 0, 0, 0, 4, 0, 0, 0,
    0x61, 0x2E, 0x70, 0x6E, 0x67, 0x69, 0x6D, 0x61, 0x67, 0x65, 0x2F, 0x70, 0x6E, 0x67,
    0x89, 0x50, 0x4E, 0x47,
  ];
  c.eq(pvDec[0].data?.toList().join(','), expPaste.join(','), 'paste wire bytes exact');
  c.eq(pvDec[1].payload0, nvPasteFlagHasText | nvPasteFlagTruncated, 'empty text + truncated flags');
  c.eq(pvDec[1].data, null, 'empty text paste has no arena bytes');
  c.eq(pvDec[2].layoutEvent, NvLayoutEvent.visibility, 'visibility kind');
  c.eq(pvDec[2].payload0, nvVisibilityFlagVisible | nvVisibilityFlagInitial, 'visibility flags');
  // Decoded structured paste fields round-trip cleanly.
  c.eq(pvDec[0].pasteText, 'hi', 'decoded pasteText');
  c.eq(pvDec[0].pasteHtml, '<b>x</b>', 'decoded pasteHtml');
  c.eq(pvDec[0].pasteTruncated, false, 'decoded pasteTruncated');
  c.eq(pvDec[0].pasteFiles?.length, 1, 'decoded pasteFiles count');
  c.eq(pvDec[0].pasteFiles?[0].name, 'a.png', 'decoded paste file name');
  c.eq(pvDec[0].pasteFiles?[0].mime, 'image/png', 'decoded paste file mime');
  c.eq(pvDec[0].pasteFiles?[0].bytes.toList().join(','), '137,80,78,71', 'decoded paste file bytes');
  c.eq(pvDec[1].pasteText, '', 'decoded empty pasteText');
  c.eq(pvDec[1].pasteHtml, null, 'decoded absent pasteHtml');
  c.eq(pvDec[1].pasteTruncated, true, 'decoded pasteTruncated true');
  // Malformed Paste and Visibility records are rejected on ingress.
  void expectErr(EventBatch b, EventBatchErrorKind kind, String label) {
    var threw = false;
    try { EventBatch.fromWireBytes(b.toWireBytes()); } on EventBatchException catch (e) { threw = e.kind == kind; }
    c.that(threw, label);
  }
  expectErr(EventBatch.encode([RuntimeEvent.table(nvTableInteraction, NvInteractionEvent.paste.code, nodeId: 5, payload: [nvPasteFlagHasText, 0, 0, 0, 0, 0], data: Uint8List.fromList([0x54, 0x53, 0x41, 0x50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))]), EventBatchErrorKind.invalidPaste, 'reject non-empty zero-payload paste');
  expectErr(EventBatch.encode([RuntimeEvent.table(nvTableInteraction, NvInteractionEvent.paste.code, nodeId: 5, payload: [nvPasteFlagHasText, 0, 2, 0, 0, 0], data: Uint8List.fromList([0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFE]))]), EventBatchErrorKind.invalidUtf8, 'reject invalid UTF-8 paste');
  expectErr(EventBatch.encode([RuntimeEvent.table(nvTableLayout, NvLayoutEvent.visibility.code, nodeId: 6, payload: [nvVisibilityFlagVisible, 0x7FC00000, 0, 0, 0, 0])]), EventBatchErrorKind.invalidVisibility, 'reject NaN visibility ratio');
  // Non-paste interaction events must not fall through into paste decoding.
  final nonPaste = EventBatch.fromWireBytes(EventBatch.encode([
    RuntimeEvent.key(NvInteractionEvent.keyDown, 5, 'Enter', 'Enter', keyCode: 13),
    RuntimeEvent.table(nvTableInteraction, NvInteractionEvent.focus.code, nodeId: 5, data: Uint8List.fromList([1, 2, 3])),
  ]).toWireBytes()).decodeEvents();
  c.eq(nonPaste[0].pasteText, null, 'keyDown has no pasteText');
  c.eq(nonPaste[0].pasteTruncated, false, 'keyDown not pasteTruncated');
  c.eq(nonPaste[1].pasteText, null, 'focus with raw bytes does not decode as paste');
  c.eq(nonPaste[1].pasteTruncated, false, 'focus with raw bytes not pasteTruncated');
}
