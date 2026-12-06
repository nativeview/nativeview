import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  BatchError,
  BatchReplyTable,
  Key64,
  ModStatus,
  WIRE_DEFAULT_MAX_BYTES,
  WIRE_DEFAULT_MAX_DEPTH,
  WireCodecError,
  WireReader,
  WireWriter,
  nextBatchGen,
  writeBatchHeader,
} from '../src/index.ts';

test('WireCodec security caps (16 MiB, depth 64) and patchU32', () => {
  const w = new WireWriter();
  w.putU32(0x1122_3344);
  w.putU32(0);
  w.patchU32(4, 0xaabb_ccdd);
  const r = new WireReader(w.toBytes());
  assert.equal(r.readU32(), 0x1122_3344);
  assert.equal(r.readU32(), 0xaabb_ccdd);
  r.requireEnd();

  assert.throws(() => w.patchU32(-1, 1), (e: unknown) => e instanceof WireCodecError);
  assert.throws(() => w.patchU32(5, 1), (e: unknown) => e instanceof WireCodecError);

  const over = new WireWriter();
  over.putU32(WIRE_DEFAULT_MAX_BYTES + 1);
  const overBytes = over.toBytes();
  assert.throws(
    () => new WireReader(overBytes).readBytes(),
    (e: unknown) => e instanceof WireCodecError && e.kind === 'lenOverflow',
  );
  assert.throws(
    () => new WireReader(overBytes).readStr(),
    (e: unknown) => e instanceof WireCodecError && e.kind === 'lenOverflow',
  );

  const dr = new WireReader(new Uint8Array(0));
  for (let i = 0; i < WIRE_DEFAULT_MAX_DEPTH; i += 1) dr.enterDepth();
  assert.throws(
    () => dr.enterDepth(),
    (e: unknown) => e instanceof WireCodecError && e.kind === 'depthExceeded',
  );
  dr.leaveDepth();
  dr.enterDepth();
});

test('Batch header, reply table, and wrongBatch', () => {
  const hash = new Key64(0x89ab_cdef, 0x0123_4567);
  const w = new WireWriter();
  writeBatchHeader(w, 2, hash);
  const hdr = new WireReader(w.toBytes());
  assert.deepEqual([hdr.readU8(), hdr.readU8(), hdr.readU16(), hdr.readU32()], [1, 0, 0, 2]);
  assert.deepEqual([hdr.readU32(), hdr.readU32()], [hash.lo, hash.hi]);
  hdr.requireEnd();

  // Two replies `[u16 opcode, payload]` followed by the `[offsets..., trailerStart, count]` trailer.
  const rw = new WireWriter();
  rw.putU16(1);
  rw.putU32(99);
  const second = rw.size;
  rw.putU16(2);
  rw.putStr('ok');
  const trailerStart = rw.size;
  rw.putU32(0);
  rw.putU32(second);
  rw.putU32(trailerStart);
  rw.putU32(2);
  const replies = rw.toBytes();
  const g1 = nextBatchGen();
  const g2 = nextBatchGen();
  assert.notEqual(g1, 0);
  assert.notEqual(g1, g2);

  const tbl = BatchReplyTable.parse(replies, g1, 2);
  assert.equal(tbl.read({ replyIdx: 1, batchGen: g1, expectedOpcode: 2, decode: (rr) => rr.readStr() }), 'ok');
  assert.equal(tbl.get({ replyIdx: 0, batchGen: g1, expectedOpcode: 1, decode: (rr) => rr.readU32() }), 99);
  assert.throws(
    () => tbl.read({ replyIdx: 0, batchGen: g2, expectedOpcode: 1, decode: (rr) => rr.readU32() }),
    (e: unknown) => e instanceof BatchError && e.wrongBatch === true,
  );
  assert.throws(() => BatchReplyTable.parse(replies, g1, 3), BatchError);
  assert.equal(ModStatus.Codec, -11);

  // putUsize rejects negative, non-integer, and non-safe-integer inputs
  const uw = new WireWriter();
  uw.putUsize(0);
  uw.putUsize(42);
  uw.putUsize(9007199254740991);
  const ur = new WireReader(uw.toBytes());
  assert.equal(ur.readU64(), 0n);
  assert.equal(ur.readU64(), 42n);
  assert.equal(ur.readU64(), 9007199254740991n);
  ur.requireEnd();
  for (const bad of [-1, 1.5, Number.NaN, Number.POSITIVE_INFINITY, Number.MAX_SAFE_INTEGER + 1]) {
    assert.throws(() => uw.putUsize(bad), WireCodecError);
  }
  assert.throws(() => uw.putUsize(-1n), WireCodecError);

});
