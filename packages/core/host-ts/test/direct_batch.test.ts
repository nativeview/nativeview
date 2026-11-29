import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  BatchError,
  BatchReplyTable,
  BatchReplyWriter,
  Key64,
  ModStatus,
  NVE_DIRECT_BATCH_HEADER_SIZE,
  WIRE_DEFAULT_MAX_BYTES,
  WIRE_DEFAULT_MAX_DEPTH,
  WireCodecError,
  WireReader,
  WireWriter,
  decodeWireBatchReply,
  encodeWireBatchError,
  isBatchProtocolStatus,
  nextBatchGen,
  readBatchHeader,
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

test('Batch header validation, reply table, wrongBatch, and error framing', () => {
  const hash = new Key64(0x89ab_cdef, 0x0123_4567);
  const w = new WireWriter();
  writeBatchHeader(w, 2, hash);
  w.putU16(1);
  w.putU16(2);
  const framed = w.toBytes();
  const hdr = readBatchHeader(framed, hash);
  assert.equal(hdr.opCount, 2);
  assert.equal(hdr.reader.remaining, 4);

  assert.equal(readBatchHeader(new Uint8Array(0), hash).opCount, 0);
  for (let len = 1; len < NVE_DIRECT_BATCH_HEADER_SIZE; len += 1) {
    assert.throws(() => readBatchHeader(framed.subarray(0, len), hash), BatchError);
  }
  assert.throws(
    () => readBatchHeader(framed, new Key64(0x89ab_cdee, 0x0123_4567)),
    (e: unknown) => e instanceof BatchError && e.code === ModStatus.SchemaMismatch && e.opIndex === null,
  );

  const poisoned = new BatchReplyWriter();
  assert.throws(() => poisoned.writeReply(1, () => { throw new Error('boom'); }));
  assert.throws(() => poisoned.finish(), BatchError);

  const rw = new BatchReplyWriter();
  rw.writeReply(1, (out) => out.putU32(99));
  rw.writeReply(2, (out) => out.putStr('ok'));
  const replies = rw.finish();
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

  const errFrame = encodeWireBatchError(4, ModStatus.ErrMessage, 'fail-4');
  assert.throws(
    () => decodeWireBatchReply(errFrame, true),
    (e: unknown) => e instanceof BatchError && e.code === ModStatus.ErrMessage && e.opIndex === 4 && e.message === 'fail-4',
  );
  const emptyErrFrame = encodeWireBatchError(2, ModStatus.ErrMessage, '');
  assert.throws(
    () => decodeWireBatchReply(emptyErrFrame, true),
    (e: unknown) => e instanceof BatchError && e.code === ModStatus.ErrMessage && e.opIndex === 2 && e.message === '',
  );
  assert.equal(isBatchProtocolStatus(ModStatus.Codec), true);
  assert.equal(isBatchProtocolStatus(ModStatus.NotFound), false);
});
