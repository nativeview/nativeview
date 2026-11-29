package dev.nve.host;

import dev.nve.host.generated.NveAbi;
import java.util.Arrays;

/** Unit tests for WireCodec security caps (16 MiB, depth 64, patchU32) and Phase 5 batch helpers. */
final class DirectBatchTest {
    private DirectBatchTest() {}

    static void run(Check c) {
        // 1. patchU32 + Reader(byte[], off, len) + ModStatus.decodeCode
        final WireCodec.Writer w = new WireCodec.Writer();
        w.putU32(0x11223344);
        w.putU32(0);
        w.patchU32(4, 0xAABBCCDD);
        final WireCodec.Reader r = new WireCodec.Reader(w.toByteArray());
        c.eq(r.readU32(), 0x11223344, "wire patchU32 word0");
        c.eq(r.readU32(), 0xAABBCCDD, "wire patchU32 word1");
        r.requireEnd();
        c.throwsA(WireCodec.DirectException.class, () -> w.patchU32(-1, 1), "patchU32 neg");
        c.throwsA(WireCodec.DirectException.class, () -> w.patchU32(5, 1), "patchU32 oob");

        c.eq(WireCodec.ModStatus.decodeCode(0).code, 0, "ModStatus.decodeCode Ok");
        c.throwsA(WireCodec.DirectException.class, () -> WireCodec.ModStatus.decodeCode(-999), "ModStatus invalid");

        // 2. 16 MiB cap on readBytes / readStr
        final WireCodec.Writer over = new WireCodec.Writer();
        over.putU32(WireCodec.DEFAULT_MAX_BYTES + 1);
        final byte[] overBytes = over.toByteArray();
        c.throwsA(WireCodec.DirectException.class, () -> new WireCodec.Reader(overBytes).readBytes(), "readBytes >16MiB");
        c.throwsA(WireCodec.DirectException.class, () -> new WireCodec.Reader(overBytes).readStr(), "readStr >16MiB");

        // 3. Depth cap = 64
        final WireCodec.Reader dr = new WireCodec.Reader(new byte[0]);
        for (int i = 0; i < WireCodec.DEFAULT_MAX_DEPTH; i++) {
            dr.enterDepth();
        }
        c.throwsA(WireCodec.DirectException.class, dr::enterDepth, "depth 65 throws");
        dr.leaveDepth();
        dr.enterDepth();

        // 4. Batch header validation
        final long hash = 0x0123456789ABCDEFL;
        final WireCodec.Writer bw = new WireCodec.Writer();
        WireCodec.writeBatchHeader(bw, 2, hash);
        bw.putU16(1);
        bw.putU16(2);
        final byte[] framed = bw.toByteArray();
        final WireCodec.BatchHeader hdr = WireCodec.readBatchHeader(framed, hash);
        c.eq(hdr.opCount, 2, "batch header opCount");
        c.eq(hdr.reader.remaining(), 4, "batch header remaining");

        final WireCodec.BatchHeader emptyHdr = WireCodec.readBatchHeader(new byte[0], hash);
        c.eq(emptyHdr.opCount, 0, "empty batch header");

        for (int len = 1; len < NveAbi.DIRECT_BATCH_HEADER_SIZE; len++) {
            final byte[] trunc = Arrays.copyOf(framed, len);
            c.throwsA(WireCodec.BatchException.class, () -> WireCodec.readBatchHeader(trunc, hash), "trunc header " + len);
        }
        final WireCodec.BatchException mm = c.throwsA(
            WireCodec.BatchException.class,
            () -> WireCodec.readBatchHeader(framed, hash ^ 1L),
            "schema mismatch"
        );
        if (mm != null) {
            c.eq(mm.statusCode(), WireCodec.ModStatus.SCHEMA_MISMATCH.code, "schema mismatch code");
            c.that(mm.opIndex() == null, "schema mismatch opIndex null");
        }

        // 5. Reply writer + sticky failed latch + table + wrongBatch + wire frame round-trip
        final WireCodec.BatchReplyWriter poisoned = new WireCodec.BatchReplyWriter();
        c.throwsA(RuntimeException.class, () -> poisoned.writeReply(1, out -> {
            throw new IllegalStateException("boom");
        }), "writeReply throws");
        c.throwsA(WireCodec.BatchException.class, poisoned::finish, "poisoned writer refuses finish");

        final WireCodec.BatchReplyWriter rw = new WireCodec.BatchReplyWriter();
        rw.writeReply(1, out -> out.putU32(77));
        rw.writeReply(2, out -> out.putStr("hi"));
        final byte[] replies = rw.finish();
        final int gen1 = WireCodec.nextBatchGen();
        final int gen2 = WireCodec.nextBatchGen();
        c.that(gen1 != 0 && gen1 != gen2, "unique non-zero batchGen");

        final WireCodec.BatchReplyTable tbl = WireCodec.BatchReplyTable.parse(replies, gen1, 2);
        final WireCodec.BatchReplyToken<Integer> t0 = new WireCodec.BatchReplyToken<>(0, gen1, 1, WireCodec.Reader::readU32);
        final WireCodec.BatchReplyToken<String> t1 = new WireCodec.BatchReplyToken<>(1, gen1, 2, WireCodec.Reader::readStr);
        c.eq(tbl.read(t1), "hi", "reply 1");
        c.eq(tbl.get(t0), 77, "reply 0");

        final WireCodec.BatchReplyToken<Integer> stale = new WireCodec.BatchReplyToken<>(0, gen2, 1, WireCodec.Reader::readU32);
        final WireCodec.BatchException wb = c.throwsA(WireCodec.BatchException.class, () -> tbl.read(stale), "wrongBatch");
        if (wb != null) c.that(wb.isWrongBatch(), "wrongBatch flag");

        final byte[] errFrame = WireCodec.encodeBatchErrFrame(3, -1, "boom");
        final WireCodec.BatchException dec = c.throwsA(
            WireCodec.BatchException.class,
            () -> WireCodec.decodeBatchFrame(errFrame, true),
            "decodeBatchFrame err"
        );
        if (dec != null) {
            c.eq(dec.statusCode(), -1, "errFrame status");
            c.that(dec.opIndex() != null && dec.opIndex() == 3, "errFrame opIndex");
            c.eq(dec.getMessage(), "boom", "errFrame message");
        }
        c.that(WireCodec.isBatchProtocolStatus(WireCodec.ModStatus.CODEC.code), "protocol status true");
        c.that(!WireCodec.isBatchProtocolStatus(WireCodec.ModStatus.NOT_FOUND.code), "protocol status false");
    }
}
