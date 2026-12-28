import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  BinCodecError,
  EventBatchBuilder,
  EventBatchReader,
  EventError,
  Key64,
  NV_EVENT_BATCH_LAYOUT,
  NV_EVENT_FLAG_CAPTURE,
  NV_EVENT_FLAG_COMPOSING,
  NV_EVENT_FLAG_CUSTOM_NAMED,
  NV_EVENT_FLAG_INLINE_KEY_UTF8,
  NV_EVENT_FLAG_KEY_SPLIT_BYTES,
  NV_EVENT_FLAG_MOD_ALT,
  NV_EVENT_FLAG_MOD_CTRL,
  NV_EVENT_FLAG_MOD_META,
  NV_EVENT_FLAG_NO_BUBBLE,
  NV_EVENT_FLAG_POINTER_EXT,
  NV_GESTURE_MAX_TOUCHES,
  NV_GESTURE_TOUCH_PHASE,
  NV_GESTURE_TOUCH_SHIFT,
  NV_GESTURE_TOUCH_SIZE,
  NV_EVENT_FLAG_RAW_POINTER,
  NV_EVENT_FLAG_SCRUB,
  NV_EVENT_FLAG_TARGET_LOCAL_NORM,
  NV_EVENT_FLAG_UTF8_BYTES,
  NV_EVENT_LAYOUT,
  NV_EVENT_SIZE,
  NV_EVENT_WIRE_HEADER_SIZE,
  NV_EVENT_WIRE_MAGIC,
  NV_EVENT_WIRE_VERSION,
  NV_GESTURE_EVENT,
  NV_GESTURE_PHASE,
  NV_GESTURE_PHASE_SHIFT,
  NV_INTERACTION_EVENT,
  NV_PAN_EXT_SIZE,
  NV_TABLE_GESTURE,
  NV_TRACKPAD_PHASE,
  NV_POINTER_EXT_SIZE,
  NV_POINTER_ID_ALL,
  NV_POINTER_TYPE_PEN,
  NV_POINTER_TYPE_TOUCH,
  NV_LAYOUT_EVENT,
  NV_SCROLL_EVENT,
  NV_TABLE_CUSTOM,
  NV_TABLE_INTERACTION,
  NV_TABLE_LAYOUT,
  NV_TABLE_SCROLL,
  RAW_EVENT_BYTES_LAYOUT,
  eventFlagsFromModifiers,
  eventFlagsWithPointerButton,
} from '../src/index.ts';
import type { EventErrorKind } from '../src/index.ts';

function expectEventError(kind: EventErrorKind, fn: () => unknown, what: string): void {
  assert.throws(fn, (e: unknown) => e instanceof EventError && e.kind === kind, what);
}

function buildRawWire(eventBytes: Uint8Array, arena: Uint8Array, version = NV_EVENT_WIRE_VERSION): Uint8Array {
  const out = new Uint8Array(NV_EVENT_WIRE_HEADER_SIZE + eventBytes.byteLength + arena.byteLength);
  const hdr = new DataView(out.buffer);
  hdr.setUint32(0, NV_EVENT_WIRE_MAGIC, true);
  hdr.setUint16(4, version, true);
  hdr.setUint32(6, eventBytes.byteLength / NV_EVENT_SIZE, true);
  hdr.setUint32(10, arena.byteLength, true);
  out.set(eventBytes, NV_EVENT_WIRE_HEADER_SIZE);
  out.set(arena, NV_EVENT_WIRE_HEADER_SIZE + eventBytes.byteLength);
  return out;
}

test('EventBatchBuilder + NV0V v2 wire round-trip (inline/split keys, custom, raw bytes, 64-bit timestamps)', () => {
  const b = new EventBatchBuilder(2, 16); // forces buffer growth
  const surface = 1;
  const node = ((2 << 24) | 7) >>> 0;
  const tsBig = new Key64(0x1234_5678, 0xf00d_cafe); // > 2^53

  b.pushPress(surface, node, new Key64(10, 0), 12.5, 24.5);
  b.pushContextMenu(surface, node, new Key64(15, 0), 3.0, 4.0);
  b.pushFocus(surface, node, new Key64(16, 0));
  b.pushBlur(surface, node, new Key64(17, 0));
  b.pushScroll(surface, node, new Key64(20, 0), 1.0, 2.0, 300.0, 900.0);
  const sampleTable = Key64.of('nv.test.sample');
  b.pushTableEventText(sampleTable, surface, node, new Key64(30, 0), 0, 0, [0, 0, 0, 0, 0, 0], 'hello 你好');
  b.pushTableEventText(sampleTable, surface, node, new Key64(40, 0), 1, 0, [0, 0, 0, 0, 0, 0], 'submitted');
  b.pushTableEventText(sampleTable, surface, node, new Key64(50, 0), 3, 0, [0, 0, 0, 0, 0, 0], 'nihao');
  b.pushLayout(surface, node, new Key64(60, 0), 4.0, 8.0, 120.0, 48.0);
  // Short key (<= 16 B) uses inline UTF-8 fast path.
  b.pushKeyDown(
    surface,
    node,
    new Key64(70, 0),
    'Enter',
    'Enter',
    eventFlagsFromModifiers(true, false, true, false, false) | NV_EVENT_FLAG_COMPOSING,
    13,
  );
  // Exact 16-byte key also fits inline.
  const key16 = '0123456789abcdef';
  b.pushKeyUp(surface, node, new Key64(75, 0), key16, 'KeyA', 0, 65);
  // Long key (> 16 B) spills into KEY_SPLIT_BYTES arena.
  const longKey = 'DeadCombinedVeryLongKeyName🚀';
  b.pushKeyDown(surface, node, new Key64(80, 0), longKey, 'Unidentified', NV_EVENT_FLAG_MOD_CTRL, 229);
  b.pushPointer(
    surface,
    node,
    new Key64(90, 0),
    NV_INTERACTION_EVENT.POINTER_DOWN,
    11.0,
    22.0,
    3,
    eventFlagsWithPointerButton(NV_EVENT_FLAG_CAPTURE, 2),
    5,
    2,
  );
  b.pushWheel(surface, node, new Key64(100, 0), -3.0, 12.0, NV_EVENT_FLAG_MOD_ALT);
  b.pushCustom(surface, node, tsBig, 'analytics.click', Uint8Array.of(1, 2, 3, 4));
  b.pushCustom(surface, node, new Key64(110, 0), 'close', undefined, NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_UTF8_BYTES);
  const modKey = Key64.of('acme.map_view');
  b.pushTableEvent(
    modKey,
    surface,
    node,
    new Key64(120, 0),
    3,
    NV_EVENT_FLAG_UTF8_BYTES, // internal framing bit must be stripped for raw bytes!
    [42, 0x89ab_cdef, 0x0123_4567, 0, 0, 0],
    Uint8Array.of(0xff, 0xfe),
  );
  b.pushScrollSnap(surface, node, new Key64(130, 0), 320.0, 0.0, 960.0, 200.0);

  assert.equal(b.length, 18);
  const wire = b.encodeWire();
  assert.equal(wire.byteLength, NV_EVENT_WIRE_HEADER_SIZE + 18 * NV_EVENT_SIZE + b.bytesLen);

  // Both sealed O(1) reader and wire-decoded reader agree completely.
  for (const view of [b.toReader(), EventBatchReader.decodeWire(wire)]) {
    assert.equal(view.length, 18);
    assert.equal([...view].length, 18);

    const e0 = view.get(0);
    assert.ok(e0.table.equals(NV_TABLE_INTERACTION));
    assert.equal(e0.event, NV_INTERACTION_EVENT.PRESS);
    assert.equal(e0.surface, surface);
    assert.equal(e0.node, node);
    assert.deepEqual([e0.x, e0.y], [12.5, 24.5]);

    const e4 = view.get(4);
    assert.ok(e4.table.equals(NV_TABLE_SCROLL));
    assert.equal(e4.event, NV_SCROLL_EVENT.SCROLL);
    assert.deepEqual([e4.x, e4.y, e4.width, e4.height], [1.0, 2.0, 300.0, 900.0]);

    const e5 = view.get(5);
    assert.ok(e5.table.equals(sampleTable));
    assert.equal(e5.event, 0);
    assert.equal(e5.text(), 'hello 你好');

    const e8 = view.get(8);
    assert.ok(e8.table.equals(NV_TABLE_LAYOUT));
    assert.equal(e8.event, NV_LAYOUT_EVENT.LAYOUT);
    assert.deepEqual([e8.x, e8.y, e8.width, e8.height], [4.0, 8.0, 120.0, 48.0]);

    const e9 = view.get(9);
    assert.ok((e9.flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) !== 0);
    assert.equal(e9.key(), 'Enter');
    assert.equal(e9.code(), 'Enter');
    assert.equal(e9.text(), '', 'inline key physical code never leaks as text()');
    assert.ok(e9.meta && e9.shift && !e9.ctrl && e9.hasPrimaryModifier && e9.isComposing);
    assert.equal(e9.keyCode, 13);

    const e10 = view.get(10);
    assert.ok((e10.flags & NV_EVENT_FLAG_INLINE_KEY_UTF8) !== 0);
    assert.equal(e10.key(), key16);
    assert.equal(e10.code(), 'KeyA');
    assert.equal(e10.text(), '', '16-byte inline key physical code never leaks as text()');

    const e11 = view.get(11);
    assert.ok((e11.flags & NV_EVENT_FLAG_KEY_SPLIT_BYTES) !== 0);
    assert.equal(e11.key(), longKey);
    assert.equal(e11.code(), 'Unidentified');
    assert.equal(e11.text(), '', 'KEY_SPLIT_BYTES is never exposed as text()');
    assert.ok(e11.ctrl && e11.hasPrimaryModifier);

    const e12 = view.get(12);
    assert.equal(e12.pointerId, 3);
    assert.equal(e12.pointerButton, 2);
    assert.equal(e12.pointerButtons, 5);
    assert.equal(e12.pointerType, 2);
    assert.ok(e12.isCapture);

    const e13 = view.get(13);
    assert.deepEqual([e13.deltaX, e13.deltaY], [-3.0, 12.0]);
    assert.ok(e13.alt);

    const e14 = view.get(14);
    assert.ok(e14.table.equals(NV_TABLE_CUSTOM));
    assert.ok(e14.isCustom);
    assert.ok(e14.bubbles);
    assert.equal(e14.timestamp.toBigInt(), tsBig.toBigInt(), '64-bit timestamp exact');
    assert.equal(e14.customName(), 'analytics.click');
    assert.deepEqual(e14.customData(), Uint8Array.of(1, 2, 3, 4));

    const e15 = view.get(15);
    assert.ok(e15.table.equals(NV_TABLE_CUSTOM));
    assert.ok(e15.isCustom);
    assert.equal(e15.bubbles, false);
    assert.equal(e15.flags, (NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_CUSTOM_NAMED) >>> 0);
    assert.equal(e15.customName(), 'close');
    assert.equal(e15.customData().byteLength, 0);

    const e16 = view.get(16);
    assert.ok(e16.table.equals(modKey));
    assert.equal(e16.event, 3);
    assert.deepEqual(e16.bytes(), Uint8Array.of(0xff, 0xfe));
    assert.equal(e16.text(), '', 'invalid UTF-8 never exposed as text()');
    assert.equal(e16.payloadU64(1).toBigInt(), 0x0123_4567_89ab_cdefn);

    const e17 = view.get(17);
    assert.ok(e17.table.equals(NV_TABLE_SCROLL));
    assert.equal(e17.event, NV_SCROLL_EVENT.SNAP);
    assert.deepEqual([e17.x, e17.y, e17.width, e17.height], [320.0, 0.0, 960.0, 200.0]);
  }

  // clear() reuses builder cleanly
  b.clear();
  assert.ok(b.isEmpty && b.bytesLen === 0);
  assert.equal(EventBatchReader.decodeWire(b.encodeWire()).length, 0);

  // pushScrollPrepare wire round-trip
  b.pushScrollPrepare(1, 9, new Key64(62, 0), 0.0, 600.0, 400.0, 900.0);
  const prepView = EventBatchReader.decodeWire(b.encodeWire());
  assert.equal(prepView.length, 1);
  const pe = prepView.get(0);
  assert.ok(pe.table.equals(NV_TABLE_SCROLL));
  assert.equal(pe.event, NV_SCROLL_EVENT.PREPARE);
  assert.deepEqual([pe.x, pe.y, pe.width, pe.height], [0.0, 600.0, 400.0, 900.0]);
});

test('EventBatchReader.fromLinearMemory reads wasm32 NvEventBatch', () => {
  const b = new EventBatchBuilder();
  b.pushKeyDown(1, 7, new Key64(42, 0), 'Escape', 'Escape', NV_EVENT_FLAG_MOD_META, 27);
  const memory = new ArrayBuffer(1024);
  const bytes = new Uint8Array(memory);
  const mem = new DataView(memory);
  const evPtr = 128;
  const arenaPtr = 256;
  const batchPtr = 64;
  bytes.set(b.eventsBytes, evPtr);
  bytes.set(b.arenaBytes, arenaPtr);
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.events, evPtr, true);
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.bytes, arenaPtr, true);
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.eventCount, b.length, true);
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.bytesLen, b.bytesLen, true);

  const view = EventBatchReader.fromLinearMemory(memory, batchPtr);
  assert.equal(view.length, 1);
  assert.equal(view.get(0).key(), 'Escape');
  assert.equal(view.get(0).code(), 'Escape');
  assert.ok(view.get(0).meta);

  // Null pointers with non-zero counts are rejected
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.events, 0, true);
  expectEventError('truncated', () => EventBatchReader.fromLinearMemory(memory, batchPtr), 'null events ptr');
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.events, evPtr, true);
  mem.setUint32(batchPtr + NV_EVENT_BATCH_LAYOUT.bytes, 0, true);
  expectEventError('truncated', () => EventBatchReader.fromLinearMemory(memory, batchPtr), 'null bytes ptr');
});

test('adversarial NV0V v2 wire frames, validation errors, handle canonicalization, and lone surrogates', () => {
  const b = new EventBatchBuilder();
  b.pushPress(1, 1, new Key64(1, 0), 0, 0);
  const goodWire = b.encodeWire();

  expectEventError('truncated', () => EventBatchReader.decodeWire(goodWire.subarray(0, 10)), 'truncated header');
  const badMagic = goodWire.slice();
  badMagic[0]! ^= 0xff;
  expectEventError('invalidMagic', () => EventBatchReader.decodeWire(badMagic), 'bad magic');
  // NV0V v1 is rejected (v2 only)
  const v1 = goodWire.slice();
  v1[4] = 1;
  expectEventError('unsupportedVersion', () => EventBatchReader.decodeWire(v1), 'NV0V v1 rejected');
  const trailing = new Uint8Array(goodWire.length + 1);
  trailing.set(goodWire);
  expectEventError('trailingBytes', () => EventBatchReader.decodeWire(trailing), 'trailing byte');

  // Span out of bounds / u32 overflow
  const oob = new Uint8Array(NV_EVENT_SIZE);
  const oobV = new DataView(oob.buffer);
  oobV.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.offset, 0xffff_ffff, true);
  oobV.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 2, true);
  expectEventError('spanOutOfBounds', () => EventBatchReader.decodeWire(buildRawWire(oob, Uint8Array.of(1, 2, 3))), 'span overflow');

  // Invalid UTF-8 under UTF8_BYTES
  const badUtf8 = new Uint8Array(NV_EVENT_SIZE);
  const badUtf8V = new DataView(badUtf8.buffer);
  badUtf8V.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_UTF8_BYTES, true);
  badUtf8V.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 2, true);
  expectEventError('invalidUtf8', () => EventBatchReader.decodeWire(buildRawWire(badUtf8, Uint8Array.of(0xff, 0xfe))), 'bad utf8');

  // Inline key length > 16 and invalid inline UTF-8
  const badInlineLen = new Uint8Array(NV_EVENT_SIZE);
  const badInlineLenV = new DataView(badInlineLen.buffer);
  badInlineLenV.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_INLINE_KEY_UTF8, true);
  badInlineLenV.setUint32(NV_EVENT_LAYOUT.payload + 4, 17, true);
  expectEventError('invalidInlineKeyLen', () => EventBatchReader.decodeWire(buildRawWire(badInlineLen, new Uint8Array(0))), 'inline len 17');

  const badInlineUtf8 = new Uint8Array(NV_EVENT_SIZE);
  const badInlineUtf8V = new DataView(badInlineUtf8.buffer);
  badInlineUtf8V.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_INLINE_KEY_UTF8, true);
  badInlineUtf8V.setUint32(NV_EVENT_LAYOUT.payload + 4, 2, true);
  badInlineUtf8V.setUint32(NV_EVENT_LAYOUT.payload + 8, 0x0000_feff, true);
  expectEventError('invalidUtf8', () => EventBatchReader.decodeWire(buildRawWire(badInlineUtf8, new Uint8Array(0))), 'inline bad utf8');

  // Conflicting framing flags
  const conflict = new Uint8Array(NV_EVENT_SIZE);
  new DataView(conflict.buffer).setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_INLINE_KEY_UTF8 | NV_EVENT_FLAG_KEY_SPLIT_BYTES, true);
  expectEventError('conflictingFlags', () => EventBatchReader.decodeWire(buildRawWire(conflict, new Uint8Array(0))), 'conflicting flags');

  // Split key cutting inside multi-byte UTF-8 character (`🚀` = 4 bytes, split at byte 2)
  const splitMid = new Uint8Array(NV_EVENT_SIZE);
  const splitMidV = new DataView(splitMid.buffer);
  splitMidV.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_KEY_SPLIT_BYTES | NV_EVENT_FLAG_UTF8_BYTES, true);
  splitMidV.setUint32(NV_EVENT_LAYOUT.payload + 4, 2, true);
  splitMidV.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 4, true);
  expectEventError('invalidUtf8', () => EventBatchReader.decodeWire(buildRawWire(splitMid, new TextEncoder().encode('🚀'))), 'split mid codepoint');

  // Split key length exceeding event bytes
  const splitOob = new Uint8Array(NV_EVENT_SIZE);
  const splitOobV = new DataView(splitOob.buffer);
  splitOobV.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_KEY_SPLIT_BYTES, true);
  splitOobV.setUint32(NV_EVENT_LAYOUT.payload + 4, 9, true);
  splitOobV.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 2, true);
  expectEventError('invalidSplitKeyLen', () => EventBatchReader.decodeWire(buildRawWire(splitOob, Uint8Array.of(97, 98))), 'split len > bytes');

  // Custom name length exceeding event bytes
  const customOob = new Uint8Array(NV_EVENT_SIZE);
  const customOobV = new DataView(customOob.buffer);
  customOobV.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_CUSTOM_NAMED, true);
  customOobV.setUint32(NV_EVENT_LAYOUT.payload, 10, true);
  customOobV.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 2, true);
  expectEventError('invalidCustomNameLen', () => EventBatchReader.decodeWire(buildRawWire(customOob, Uint8Array.of(97, 98))), 'custom len > bytes');

  // Non-canonical index-0 handle bits (0x0500_0000) canonicalize to 0 on read
  const nonCanon = new Uint8Array(NV_EVENT_SIZE);
  const nonCanonV = new DataView(nonCanon.buffer);
  nonCanonV.setUint32(NV_EVENT_LAYOUT.surface, 0x0500_0000, true);
  nonCanonV.setUint32(NV_EVENT_LAYOUT.node, 0x0500_0000, true);
  const rCanon = EventBatchReader.decodeWire(buildRawWire(nonCanon, new Uint8Array(0)));
  assert.equal(rCanon.get(0).surface, 0);
  assert.equal(rCanon.get(0).node, 0);

  // `CUSTOM_NAMED | UTF8_BYTES` never leaks name+payload through `text()`
  const customUtf8 = new Uint8Array(NV_EVENT_SIZE);
  const customUtf8V = new DataView(customUtf8.buffer);
  customUtf8V.setUint32(NV_EVENT_LAYOUT.flags, NV_EVENT_FLAG_CUSTOM_NAMED | NV_EVENT_FLAG_UTF8_BYTES, true);
  customUtf8V.setUint32(NV_EVENT_LAYOUT.payload, 4, true);
  customUtf8V.setUint32(NV_EVENT_LAYOUT.bytes + RAW_EVENT_BYTES_LAYOUT.len, 8, true);
  const rCustom = EventBatchReader.decodeWire(buildRawWire(customUtf8, new TextEncoder().encode('pingdata')));
  assert.equal(rCustom.get(0).text(), '');
  assert.equal(rCustom.get(0).customName(), 'ping');
  assert.equal(new TextDecoder().decode(rCustom.get(0).customData()), 'data');

  // Lone surrogates throw BinCodecError('invalidUtf8') atomically without adding an event
  const atomic = new EventBatchBuilder();
  assert.throws(() => atomic.pushTableEventText(Key64.of('nv.test.sample'), 1, 1, Key64.ZERO, 0, 0, [0, 0, 0, 0, 0, 0], '\ud800'), (e: unknown) => e instanceof BinCodecError && e.kind === 'invalidUtf8');
  assert.throws(() => atomic.pushKeyDown(1, 1, Key64.ZERO, '\udc00', 'KeyA', 0, 65), BinCodecError);
  assert.throws(() => atomic.pushCustom(1, 1, Key64.ZERO, 'bad\ud800'), BinCodecError);
  assert.throws(() => atomic.pushTableEventText(Key64.of('nv.test.media'), 1, 1, Key64.ZERO, 4, 0, [0, 0, 0, 0, 0, 0], '\ud800'), BinCodecError);
  assert.equal(atomic.length, 0);

  // Generic pushTableEvent + pushTableEventText full round-trip (words[6], flags, UTF-8 text).
  const tblKey = Key64.of('nv.test.media');
  const tb = new EventBatchBuilder();
  tb.pushTableEvent(
    tblKey, 2, 42, new Key64(1234, 0), 3,
    NV_EVENT_FLAG_MOD_META | NV_EVENT_FLAG_UTF8_BYTES | NV_EVENT_FLAG_CUSTOM_NAMED,
    [11, 22, 33, 44, 55, 66],
    Uint8Array.of(0x01, 0xff, 0xfe),
  );
  tb.pushTableEventText(
    tblKey, 2, 43, new Key64(1235, 0), 4,
    NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_CUSTOM_NAMED,
    [101, 202, 303, 404, 505, 606],
    'status: café 🚀',
  );
  tb.pushTableEventText(
    tblKey, 2, 44, new Key64(1236, 0), 6,
    NV_EVENT_FLAG_MOD_ALT,
    [1, 2, 3, 4, 5, 6],
    '',
  );
  const tr = EventBatchReader.decodeWire(tb.encodeWire());
  assert.equal(tr.length, 3);
  const t0 = tr.get(0);
  assert.ok(t0.table.equals(tblKey));
  assert.equal(t0.event, 3);
  assert.equal(t0.flags, NV_EVENT_FLAG_MOD_META);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((i) => t0.payloadU32(i)), [11, 22, 33, 44, 55, 66]);
  assert.deepEqual([...t0.bytes()], [0x01, 0xff, 0xfe]);
  assert.equal(t0.text(), '');

  const t1 = tr.get(1);
  assert.ok(t1.table.equals(tblKey));
  assert.equal(t1.event, 4);
  assert.equal(t1.flags, (NV_EVENT_FLAG_NO_BUBBLE | NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_UTF8_BYTES) >>> 0);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((i) => t1.payloadU32(i)), [101, 202, 303, 404, 505, 606]);
  assert.equal(t1.text(), 'status: café 🚀');

  const t2 = tr.get(2);
  assert.ok(t2.table.equals(tblKey));
  assert.equal(t2.event, 6);
  assert.equal(t2.flags, (NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_UTF8_BYTES) >>> 0);
  assert.deepEqual([0, 1, 2, 3, 4, 5].map((i) => t2.payloadU32(i)), [1, 2, 3, 4, 5, 6]);
  assert.equal(t2.bytes().byteLength, 0);
  assert.equal(t2.text(), '');
});

test('raw pointer samples, isPrimary and NvPointerExt round-trip', () => {
  const b = new EventBatchBuilder();
  const ts = new Key64(7, 0);
  b.pushPointer(1, 5, ts, NV_INTERACTION_EVENT.POINTER_DOWN, 1, 2, 9, NV_EVENT_FLAG_RAW_POINTER, 1, NV_POINTER_TYPE_TOUCH, true);
  b.pushPointerRaw(1, ts, NV_INTERACTION_EVENT.POINTER_MOVE, 3, 4, 4, 0, 1, NV_POINTER_TYPE_PEN, {
    pressure: 2, tangentialPressure: 0, tiltX: 30, tiltY: Number.NaN, twist: 90, width: 4, height: 6,
  });
  b.pushPointerRaw(1, ts, NV_INTERACTION_EVENT.POINTER_CANCEL, 0, 0, NV_POINTER_ID_ALL, NV_EVENT_FLAG_POINTER_EXT);
  const r = EventBatchReader.decodeWire(b.encodeWire());
  const down = r.get(0);
  assert.ok(down.isPrimary && !down.isRawPointer, 'a targeted event never carries RAW_POINTER');
  assert.equal(down.node, 5);
  assert.equal(down.pointerType, NV_POINTER_TYPE_TOUCH);
  assert.equal(down.pointerExt(), null);
  const mv = r.get(1);
  assert.ok(mv.isRawPointer && !mv.isPrimary && mv.node === 0);
  assert.equal(mv.pointerButtons, 1);
  assert.equal(mv.bytes().byteLength, NV_POINTER_EXT_SIZE);
  assert.deepEqual(mv.pointerExt(), { pressure: 1, tangentialPressure: 0, tiltX: 30, tiltY: 0, twist: 90, width: 4, height: 6 });
  const cancel = r.get(2);
  assert.equal(cancel.pointerId, NV_POINTER_ID_ALL);
  assert.ok(cancel.isRawPointer && (cancel.flags & NV_EVENT_FLAG_POINTER_EXT) === 0, 'no record, no POINTER_EXT');
});

test('NvPointerExt and pointer ingress validation parity with Rust', () => {
  const makeWire = (
    eventId: number, node: number, flags: number, p: readonly [number, number, number, number, number, number],
    arena: Uint8Array = new Uint8Array(0), tsLo = 100, tsHi = 0,
  ): Uint8Array => {
    const out = new Uint8Array(14 + 64 + arena.byteLength);
    const v = new DataView(out.buffer);
    v.setUint32(0, 0x5630_564e, true); v.setUint16(4, 2, true); v.setUint32(6, 1, true); v.setUint32(10, arena.byteLength, true);
    const b = 14;
    v.setUint32(b, tsLo, true); v.setUint32(b + 4, tsHi, true);
    v.setUint32(b + 8, NV_TABLE_INTERACTION.lo, true); v.setUint32(b + 12, NV_TABLE_INTERACTION.hi, true);
    v.setUint32(b + 16, 1, true); v.setUint32(b + 20, node, true);
    v.setUint32(b + 24, eventId, true); v.setUint32(b + 28, flags, true);
    p.forEach((w, i) => v.setUint32(b + 32 + i * 4, w >>> 0, true));
    v.setUint32(b + 56, 0, true); v.setUint32(b + 60, arena.byteLength, true);
    out.set(arena, 14 + 64);
    return out;
  };
  const extBuf = (
    fields: [number, number, number, number, number, number, number],
    samples: Array<[number, number, number, number]> = [],
  ): Uint8Array => {
    const buf = new Uint8Array(NV_POINTER_EXT_SIZE + samples.length * 24);
    const v = new DataView(buf.buffer);
    fields.forEach((x, i) => v.setFloat32(i * 4, x, true));
    v.setUint32(28, samples.length, true);
    samples.forEach(([ts, x, y, pr], i) => {
      const o = NV_POINTER_EXT_SIZE + i * 24;
      v.setUint32(o, ts, true); v.setUint32(o + 4, 0, true);
      v.setFloat32(o + 8, x, true); v.setFloat32(o + 12, y, true); v.setFloat32(o + 16, pr, true);
    });
    return buf;
  };
  const expectKind = (raw: Uint8Array, kind: string) => {
    assert.throws(() => EventBatchReader.decodeWire(raw), (err: unknown) => err instanceof EventError && err.kind === kind);
  };
  // Pointer flag on non-pointer event (Wheel).
  expectKind(makeWire(NV_INTERACTION_EVENT.WHEEL, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, 0, 0, 0, 0]), 'invalidPointer');
  // Reserved payload[3] bits, unknown pointer type, non-finite coord, targeted RAW_POINTER, non-raw RAW_POINTER.
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_DOWN, 1, 0, [0, 0, 1, 0x0200_0000, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_DOWN, 1, 0, [0, 0, 1, 3 << 16, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_DOWN, 1, 0, [0x7fc0_0000, 0, 1, 0, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_DOWN, 5, NV_EVENT_FLAG_RAW_POINTER, [0, 0, 1, 0, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_ENTER, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, 1, 0, 0, 0]), 'invalidPointer');
  // SCRUB on a non-pointer event, with RAW_POINTER, naming a node and a host row, or on a boundary kind.
  expectKind(makeWire(NV_INTERACTION_EVENT.WHEEL, 0, NV_EVENT_FLAG_SCRUB, [0, 0, 0, 0, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 0, NV_EVENT_FLAG_SCRUB | NV_EVENT_FLAG_RAW_POINTER, [0, 0, 1, 0, 0, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 5, NV_EVENT_FLAG_SCRUB, [0, 0, 1, 0, 3, 0]), 'invalidPointer');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_LEAVE, 5, NV_EVENT_FLAG_SCRUB, [0, 0, 1, 0, 0, 0]), 'invalidPointer');
  // POINTER_EXT: short buffer, out-of-range pressure/twist, clashing UTF8 flag, bad coalesced order/future/pressure.
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], new Uint8Array(16)), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([1.5, 0, 0, 0, 0, 0, 0])), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([0.5, 0, 0, 0, 360, 0, 0])), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT | NV_EVENT_FLAG_UTF8_BYTES, [0, 0, 1, 0, 0, 0], extBuf([0.5, 0, 0, 0, 0, 0, 0])), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([0.5, 0, 0, 0, 0, 0, 0], [[50, 1, 2, 0.5], [40, 2, 3, 0.5]]), 100), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([0.5, 0, 0, 0, 0, 0, 0], [[101, 1, 2, 0.5]]), 100), 'invalidPointerExt');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([0.5, 0, 0, 0, 0, 0, 0], [[50, 1, 2, 1.2]]), 100), 'invalidPointerExt');
  // Valid POINTER_EXT with ordered coalesced samples passes.
  const ok = EventBatchReader.decodeWire(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_POINTER_EXT, [0, 0, 1, 0, 0, 0], extBuf([0.5, -0.5, -90, 90, 359, 4, 6], [[20, 1, 2, 0.25], [80, 3, 4, 0.75]]), 100));
  assert.equal(ok.get(0).pointerExt()?.pressure, 0.5);
  // TARGET_LOCAL_NORM: non-finite payload[4]/[5] and conflict with INLINE_KEY_UTF8 rejected.
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_TARGET_LOCAL_NORM, [0, 0, 1, 0, 0x7fc0_0000, 0]), 'invalidTargetLocalNorm');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_TARGET_LOCAL_NORM, [0, 0, 1, 0, 0, 0x7f80_0000]), 'invalidTargetLocalNorm');
  expectKind(makeWire(NV_INTERACTION_EVENT.POINTER_MOVE, 1, NV_EVENT_FLAG_TARGET_LOCAL_NORM | NV_EVENT_FLAG_INLINE_KEY_UTF8, [0, 0, 1, 0, 0, 0]), 'conflictingFlags');
});

test('raw trackpad samples round-trip and ingress parity with Rust', () => {
  const b = new EventBatchBuilder();
  const ts = new Key64(9, 0);
  assert.ok(b.pushMagnifyRaw(1, ts, 10, 20, 1.25, NV_TRACKPAD_PHASE.BEGAN, NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_UTF8_BYTES));
  assert.ok(b.pushRotateRaw(1, ts, 1, 2, -0.5, NV_TRACKPAD_PHASE.ENDED));
  for (const [what, pushed] of [
    ['zero scale', b.pushMagnifyRaw(1, ts, 0, 0, 0, NV_TRACKPAD_PHASE.BEGAN)],
    ['scale rounding to f32 zero', b.pushMagnifyRaw(1, ts, 0, 0, 1e-50, NV_TRACKPAD_PHASE.BEGAN)],
    ['negative scale', b.pushMagnifyRaw(1, ts, 0, 0, -1, NV_TRACKPAD_PHASE.BEGAN)],
    ['NaN x', b.pushRotateRaw(1, ts, Number.NaN, 0, 0.1, NV_TRACKPAD_PHASE.BEGAN)],
    ['f32-infinite y', b.pushRotateRaw(1, ts, 0, 1e39, 0.1, NV_TRACKPAD_PHASE.BEGAN)],
    ['infinite delta', b.pushRotateRaw(1, ts, 0, 0, Number.POSITIVE_INFINITY, NV_TRACKPAD_PHASE.BEGAN)],
    ['phase 4', b.pushRotateRaw(1, ts, 0, 0, 0.1, 4 as never)],
    ['fractional phase', b.pushRotateRaw(1, ts, 0, 0, 0.1, 1.5 as never)],
    ['negative phase', b.pushRotateRaw(1, ts, 0, 0, 0.1, -1 as never)],
    ['wheel kind', b.pushTrackpadRaw(1, ts, NV_INTERACTION_EVENT.WHEEL, 0, 0, 1, NV_TRACKPAD_PHASE.BEGAN)],
  ] as const) {
    assert.equal(pushed, false, what);
  }
  const r = EventBatchReader.decodeWire(b.encodeWire());
  assert.equal(r.length, 2);
  const m = r.get(0);
  assert.ok(m.isRawPointer && m.node === 0 && m.event === NV_INTERACTION_EVENT.MAGNIFY);
  assert.equal(m.flags, NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_RAW_POINTER);
  assert.deepEqual([m.x, m.y, m.payloadF32(2), m.payloadU32(3), m.payloadU32(4), m.payloadU32(5)], [10, 20, 1.25, NV_TRACKPAD_PHASE.BEGAN, 0, 0]);
  const rot = r.get(1);
  assert.equal(rot.event, NV_INTERACTION_EVENT.ROTATE);
  assert.deepEqual([rot.payloadF32(2), rot.payloadU32(3)], [-0.5, NV_TRACKPAD_PHASE.ENDED]);

  const wire = (table: Key64, eventId: number, node: number, flags: number, p: readonly number[], arena = new Uint8Array(0)): Uint8Array => {
    const out = new Uint8Array(14 + 64 + arena.byteLength);
    const v = new DataView(out.buffer);
    v.setUint32(0, 0x5630_564e, true); v.setUint16(4, 2, true); v.setUint32(6, 1, true); v.setUint32(10, arena.byteLength, true);
    v.setUint32(14 + 8, table.lo, true); v.setUint32(14 + 12, table.hi, true);
    v.setUint32(14 + 16, 1, true); v.setUint32(14 + 20, node, true);
    v.setUint32(14 + 24, eventId, true); v.setUint32(14 + 28, flags, true);
    p.forEach((w, i) => v.setUint32(14 + 32 + i * 4, w >>> 0, true));
    v.setUint32(14 + 60, arena.byteLength, true);
    out.set(arena, 14 + 64);
    return out;
  };
  const bits = (x: number): number => { const d = new DataView(new ArrayBuffer(4)); d.setFloat32(0, x, true); return d.getUint32(0, true); };
  const one = bits(1);
  const rejects = (bytes: Uint8Array, kind: string): void => {
    assert.throws(() => EventBatchReader.decodeWire(bytes), (e: unknown) => e instanceof EventError && e.kind === kind);
  };
  const MAG = NV_INTERACTION_EVENT.MAGNIFY;
  rejects(wire(NV_TABLE_INTERACTION, MAG, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, bits(-1), 0, 0, 0]), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, MAG, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, one, 4, 0, 0]), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, MAG, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, one, 0, 1, 0]), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, MAG, 7, NV_EVENT_FLAG_RAW_POINTER, [0, 0, one, 0, 0, 0]), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, MAG, 0, NV_EVENT_FLAG_RAW_POINTER | NV_EVENT_FLAG_TARGET_LOCAL_NORM, [0, 0, one, 0, 0, 0]), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, MAG, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, one, 0, 0, 0], new Uint8Array(4)), 'invalidTrackpad');
  rejects(wire(NV_TABLE_INTERACTION, NV_INTERACTION_EVENT.WHEEL, 0, NV_EVENT_FLAG_RAW_POINTER, [0, 0, 0, 0, 0, 0]), 'invalidPointer');
  rejects(wire(NV_TABLE_GESTURE, 8, 3, 0, [0, 0, 0, 0, 0, 0]), 'invalidGesture');
  rejects(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.TAP, 3, 0, [7 << NV_GESTURE_PHASE_SHIFT, 0, 0, 0, 0, 0]), 'invalidGesture');
  rejects(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.TAP, 3, 0, [0, 0, 0, 0, 0, 0], new Uint8Array(1)), 'invalidGesture');
  rejects(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.PAN, 3, 0, [0, 0, 0, 0, 0, 0], new Uint8Array(12)), 'invalidGesture');
  const nanPan = new Uint8Array(NV_PAN_EXT_SIZE);
  new DataView(nanPan.buffer).setFloat32(8, Number.NaN, true);
  rejects(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.PAN, 3, 0, [0, 0, 0, 0, 0, 0], nanPan), 'invalidGesture');
  rejects(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.TAP, 3, NV_EVENT_FLAG_RAW_POINTER, [0, 0, 0, 0, 0, 0]), 'invalidPointer');
  const pan = new Uint8Array(NV_PAN_EXT_SIZE);
  new DataView(pan.buffer).setFloat32(8, 300, true);
  assert.equal(EventBatchReader.decodeWire(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.PAN, 3, NV_EVENT_FLAG_MOD_ALT,
    [NV_GESTURE_PHASE.ACTIVE << NV_GESTURE_PHASE_SHIFT, 0, 0, 0, 0, 0], pan)).length, 1);
  assert.equal(EventBatchReader.decodeWire(wire(NV_TABLE_GESTURE, NV_GESTURE_EVENT.CUSTOM, 3, 0, [0, 0, 0, 0, 0, 0], new Uint8Array(3))).length, 1);
  assert.equal(EventBatchReader.decodeWire(wire(NV_TABLE_INTERACTION, MAG, 5, 0, [0, 0, one, 1, 0, 0])).length, 1, 'targeted sample');

  // Framing flags are refused on every gesture kind, not only `Custom`.
  const active = NV_GESTURE_PHASE.ACTIVE << NV_GESTURE_PHASE_SHIFT;
  for (const kind of Object.values(NV_GESTURE_EVENT)) {
    assert.equal(EventBatchReader.decodeWire(wire(NV_TABLE_GESTURE, kind, 3, NV_EVENT_FLAG_MOD_ALT, [active, 0, 0, 0, 0, 0])).length, 1, `kind ${kind}`);
    for (const f of [NV_EVENT_FLAG_UTF8_BYTES, NV_EVENT_FLAG_TARGET_LOCAL_NORM, NV_EVENT_FLAG_CUSTOM_NAMED, NV_EVENT_FLAG_INLINE_KEY_UTF8, NV_EVENT_FLAG_KEY_SPLIT_BYTES]) {
      rejects(wire(NV_TABLE_GESTURE, kind, 3, f, [active, 0, 0, 0, 0, 0]), 'invalidGesture');
    }
  }
  // Per-kind payload words (Rust `validate_emitted`).
  const nan = bits(Number.NaN), inf = bits(Number.NEGATIVE_INFINITY);
  const G = NV_GESTURE_EVENT;
  for (const [kind, w, ok] of [
    [G.TAP, [2, 1, 0], true], [G.TAP, [2, 1, 5], false],
    [G.LONG_PRESS, [500, 1, 0], true], [G.LONG_PRESS, [500, 1, 1], false],
    [G.PAN, [one, one, 3], true], [G.PAN, [nan, one, 0], false], [G.PAN, [one, inf, 0], false],
    [G.SWIPE, [nan, one, one], true], [G.SWIPE, [0, inf, one], false], [G.SWIPE, [0, one, nan], false],
    [G.PINCH, [one, one, one], true], [G.PINCH, [one, one, nan], false], [G.ROTATE, [inf, one, one], false],
    [G.STATE_CHANGE, [1, 2, 9], true], [G.STATE_CHANGE, [7, 2, 0], false], [G.STATE_CHANGE, [1, 2 | 1 << 8, 0], false],
    [G.CUSTOM, [nan, inf, 0xffff_ffff], true],
  ] as const) {
    const bytes = wire(NV_TABLE_GESTURE, kind, 3, 0, [active, 0, 0, ...w]);
    if (ok) assert.equal(EventBatchReader.decodeWire(bytes).length, 1, `kind ${kind} ${w}`);
    else rejects(bytes, 'invalidGesture');
  }
  // A manual recognizer's touch sample: the touch phase in `payload[3]` bits 8..15 and its
  // contacts as `NvGestureTouch` records (Rust `valid_touches`).
  const up = 3 | (NV_GESTURE_TOUCH_PHASE.UP << NV_GESTURE_TOUCH_SHIFT);
  const touch = (x: number, type: number): Uint8Array<ArrayBuffer> => {
    const t = new Uint8Array(NV_GESTURE_TOUCH_SIZE);
    const d = new DataView(t.buffer);
    d.setFloat32(0, x, true); d.setFloat32(4, 2, true); d.setUint32(8, 7, true); d.setUint32(12, type, true);
    return t;
  };
  const sample = (w3: number, contacts: Uint8Array<ArrayBuffer>): Uint8Array =>
    wire(NV_TABLE_GESTURE, G.STATE_CHANGE, 3, 0, [active, 0, 0, w3, 3, 0], contacts);
  const two = new Uint8Array([...touch(1, 2), ...touch(5, 1)]);
  assert.equal(EventBatchReader.decodeWire(sample(up, two)).length, 1, 'touch phase and contacts');
  assert.equal(EventBatchReader.decodeWire(sample(up, new Uint8Array(0))).length, 1, 'no contacts');
  rejects(sample(3 | (5 << NV_GESTURE_TOUCH_SHIFT), two), 'invalidGesture');
  rejects(sample(3 | (1 << 16), two), 'invalidGesture');
  rejects(sample(up, two.slice(0, 15)), 'invalidGesture');
  rejects(sample(up, touch(Number.NaN, 2)), 'invalidGesture');
  rejects(sample(up, touch(1, 3)), 'invalidGesture');
  rejects(sample(up, new Uint8Array((NV_GESTURE_MAX_TOUCHES + 1) * NV_GESTURE_TOUCH_SIZE)), 'invalidGesture');
});

test('paste and visibility wire encoding matches Rust/C++/Java/Swift/Dart byte-for-byte', () => {
  const b = new EventBatchBuilder();
  b.pushPaste(1, 5, Key64.fromSafeInteger(77), 'hi', '<b>x</b>', [{ name: 'a.png', mime: 'image/png', bytes: new Uint8Array([0x89, 0x50, 0x4e, 0x47]) }], false, NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_UTF8_BYTES);
  b.pushPaste(1, 5, Key64.fromSafeInteger(78), '', null, [], true, 0);
  b.pushVisibility(1, 6, Key64.fromSafeInteger(79), true, 0.5, 100, 50, true);
  const r = EventBatchReader.decodeWire(b.encodeWire());
  assert.equal(r.length, 3);
  const e0 = r.get(0), e1 = r.get(1), e2 = r.get(2);
  assert.equal(e0.event, NV_INTERACTION_EVENT.PASTE); assert.equal(e0.flags, NV_EVENT_FLAG_MOD_CTRL);
  assert.deepEqual([e0.payloadU32(0), e0.payloadU32(1), e0.payloadU32(2), e0.payloadU32(3)], [7, 1, 2, 8]);
  assert.deepEqual(Array.from(e0.bytes()), [
    0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0, 0x68, 0x69, 0x3c, 0x62, 0x3e, 0x78, 0x3c, 0x2f, 0x62, 0x3e,
    5, 0, 0, 0, 9, 0, 0, 0, 4, 0, 0, 0, 0x61, 0x2e, 0x70, 0x6e, 0x67, 0x69, 0x6d, 0x61, 0x67, 0x65, 0x2f, 0x70, 0x6e, 0x67, 0x89, 0x50, 0x4e, 0x47,
  ]);
  assert.equal(e1.payloadU32(0), 9); assert.equal(e1.bytes().byteLength, 0);
  assert.equal(e2.event, NV_LAYOUT_EVENT.VISIBILITY); assert.equal(e2.payloadU32(0), 3); assert.equal(e2.payloadF32(1), 0.5);
  // Ingress rejects malformed Paste (non-empty zero-payload, invalid UTF-8) and Visibility (NaN ratio).
  const bad = new EventBatchBuilder(); bad.pushTableEvent(NV_TABLE_INTERACTION, 1, 5, Key64.fromSafeInteger(1), NV_INTERACTION_EVENT.PASTE, 0, [1, 0, 0, 0, 0, 0], new Uint8Array([0x54, 0x53, 0x41, 0x50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
  assert.throws(() => EventBatchReader.decodeWire(bad.encodeWire()), (e: unknown) => e instanceof EventError && e.kind === 'invalidPaste');
  const badUtf8 = new EventBatchBuilder(); badUtf8.pushTableEvent(NV_TABLE_INTERACTION, 1, 5, Key64.fromSafeInteger(2), NV_INTERACTION_EVENT.PASTE, 0, [1, 0, 2, 0, 0, 0], new Uint8Array([0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xfe]));
  assert.throws(() => EventBatchReader.decodeWire(badUtf8.encodeWire()), (e: unknown) => e instanceof EventError && e.kind === 'invalidUtf8');
  const badVis = new EventBatchBuilder(); badVis.pushTableEvent(NV_TABLE_LAYOUT, 1, 6, Key64.fromSafeInteger(3), NV_LAYOUT_EVENT.VISIBILITY, 0, [1, 0x7fc00000, 0, 0, 0, 0]);
  assert.throws(() => EventBatchReader.decodeWire(badVis.encodeWire()), (e: unknown) => e instanceof EventError && e.kind === 'invalidVisibility');
  const clamp = new EventBatchBuilder(); clamp.pushVisibility(1, 6, Key64.fromSafeInteger(4), true, 1e40, 1e40, 1e40, false);
  const rc = EventBatchReader.decodeWire(clamp.encodeWire()).get(0); assert.deepEqual([rc.payloadF32(1), rc.payloadF32(2), rc.payloadF32(3)], [0, 0, 0]);
});
