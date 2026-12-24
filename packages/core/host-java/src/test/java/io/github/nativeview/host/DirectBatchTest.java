package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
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
        c.throwsA(DirectException.class, () -> w.patchU32(-1, 1), "patchU32 neg");
        c.throwsA(DirectException.class, () -> w.patchU32(5, 1), "patchU32 oob");

        c.eq(WireCodec.ModStatus.decodeCode(0).code, 0, "ModStatus.decodeCode Ok");
        c.throwsA(DirectException.class, () -> WireCodec.ModStatus.decodeCode(-999), "ModStatus invalid");

        // 2. 16 MiB cap on readBytes / readStr
        final WireCodec.Writer over = new WireCodec.Writer();
        over.putU32(WireCodec.DEFAULT_MAX_BYTES + 1);
        final byte[] overBytes = over.toByteArray();
        c.throwsA(DirectException.class, () -> new WireCodec.Reader(overBytes).readBytes(), "readBytes >16MiB");
        c.throwsA(DirectException.class, () -> new WireCodec.Reader(overBytes).readStr(), "readStr >16MiB");

        // 3. Depth cap = 64
        final WireCodec.Reader dr = new WireCodec.Reader(new byte[0]);
        for (int i = 0; i < WireCodec.DEFAULT_MAX_DEPTH; i++) {
            dr.enterDepth();
        }
        c.throwsA(DirectException.class, dr::enterDepth, "depth 65 throws");
        dr.leaveDepth();
        dr.enterDepth();

        // 3b. putUsize rejects negative values and encodes non-negative LE u64
        final WireCodec.Writer uw = new WireCodec.Writer();
        uw.putUsize(0L);
        uw.putUsize(42L);
        final WireCodec.Reader ur = new WireCodec.Reader(uw.toByteArray());
        c.eq(ur.readU64(), 0L, "putUsize 0");
        c.eq(ur.readU64(), 42L, "putUsize 42");
        ur.requireEnd();
        c.throwsA(DirectException.class, () -> uw.putUsize(-1L), "putUsize negative rejected");

        // 4. Batch header validation
        final long hash = 0x0123456789ABCDEFL;
        final WireCodec.Writer bw = new WireCodec.Writer();
        BatchRuntime.writeBatchHeader(bw, 2, hash);
        bw.putU16(1);
        bw.putU16(2);
        final byte[] framed = bw.toByteArray();
        final BatchRuntime.BatchHeader hdr = BatchRuntime.readBatchHeader(framed, hash);
        c.eq(hdr.opCount, 2, "batch header opCount");
        c.eq(hdr.reader.remaining(), 4, "batch header remaining");

        final BatchRuntime.BatchHeader emptyHdr = BatchRuntime.readBatchHeader(new byte[0], hash);
        c.eq(emptyHdr.opCount, 0, "empty batch header");

        for (int len = 1; len < NvAbi.DIRECT_BATCH_HEADER_SIZE; len++) {
            final byte[] trunc = Arrays.copyOf(framed, len);
            c.throwsA(BatchRuntime.BatchException.class, () -> BatchRuntime.readBatchHeader(trunc, hash), "trunc header " + len);
        }
        final BatchRuntime.BatchException mm = c.throwsA(
            BatchRuntime.BatchException.class,
            () -> BatchRuntime.readBatchHeader(framed, hash ^ 1L),
            "schema mismatch"
        );
        if (mm != null) {
            c.eq(mm.statusCode(), WireCodec.ModStatus.SCHEMA_MISMATCH.code, "schema mismatch code");
            c.that(mm.opIndex() == null, "schema mismatch opIndex null");
        }

        // 5. Reply writer + sticky failed latch + table + wrongBatch + wire frame round-trip
        final BatchRuntime.BatchReplyWriter poisoned = new BatchRuntime.BatchReplyWriter();
        c.throwsA(RuntimeException.class, () -> poisoned.writeReply(1, out -> {
            throw new IllegalStateException("boom");
        }), "writeReply throws");
        c.throwsA(BatchRuntime.BatchException.class, poisoned::finish, "poisoned writer refuses finish");

        final BatchRuntime.BatchReplyWriter rw = new BatchRuntime.BatchReplyWriter();
        rw.writeReply(1, out -> out.putU32(77));
        rw.writeReply(2, out -> out.putStr("hi"));
        final byte[] replies = rw.finish();
        final int gen1 = BatchRuntime.nextBatchGen();
        final int gen2 = BatchRuntime.nextBatchGen();
        c.that(gen1 != 0 && gen1 != gen2, "unique non-zero batchGen");

        final BatchRuntime.BatchReplyTable tbl = BatchRuntime.BatchReplyTable.parse(replies, gen1, 2);
        final BatchRuntime.BatchReplyToken<Integer> t0 = new BatchRuntime.BatchReplyToken<>(0, gen1, 1, WireCodec.Reader::readU32);
        final BatchRuntime.BatchReplyToken<String> t1 = new BatchRuntime.BatchReplyToken<>(1, gen1, 2, WireCodec.Reader::readStr);
        c.eq(tbl.read(t1), "hi", "reply 1");
        c.eq(tbl.get(t0), 77, "reply 0");

        final BatchRuntime.BatchReplyToken<Integer> stale = new BatchRuntime.BatchReplyToken<>(0, gen2, 1, WireCodec.Reader::readU32);
        final BatchRuntime.BatchException wb = c.throwsA(BatchRuntime.BatchException.class, () -> tbl.read(stale), "wrongBatch");
        if (wb != null) c.that(wb.isWrongBatch(), "wrongBatch flag");

        final byte[] errFrame = BatchRuntime.encodeBatchErrFrame(3, -1, "boom");
        final BatchRuntime.BatchException dec = c.throwsA(
            BatchRuntime.BatchException.class,
            () -> BatchRuntime.decodeBatchFrame(errFrame, true),
            "decodeBatchFrame err"
        );
        if (dec != null) {
            c.eq(dec.statusCode(), -1, "errFrame status");
            c.that(dec.opIndex() != null && dec.opIndex() == 3, "errFrame opIndex");
            c.eq(dec.getMessage(), "boom", "errFrame message");
            c.that(dec.withoutOpIndex().opIndex() == null, "withoutOpIndex strips opIndex");
        }
        final byte[] emptyErrFrame = BatchRuntime.encodeBatchErrFrame(2, -1, "");
        final BatchRuntime.BatchException emptyDec = c.throwsA(
            BatchRuntime.BatchException.class,
            () -> BatchRuntime.decodeBatchFrame(emptyErrFrame, true),
            "decodeBatchFrame empty err"
        );
        if (emptyDec != null) {
            c.eq(emptyDec.statusCode(), -1, "empty errFrame status");
            c.that(emptyDec.opIndex() != null && emptyDec.opIndex() == 2, "empty errFrame opIndex");
            c.eq(emptyDec.getMessage(), "", "empty errFrame message preserved");
        }
        c.that(BatchRuntime.isBatchProtocolStatus(WireCodec.ModStatus.CODEC.code), "protocol status true");
        c.that(!BatchRuntime.isBatchProtocolStatus(WireCodec.ModStatus.NOT_FOUND.code), "protocol status false");

        // 6. Strings as bytes: Writer.putBytes / rawBytes / encodeOptRawBytes / DirectArgs
        final String ascii = "account:alice";
        final String utf8Emoji = "hello 🌍 café 日本語";
        final String embeddedNul = "a\u0000b";
        final String[] samples = new String[] { "", ascii, utf8Emoji, embeddedNul };

        final WireCodec.Writer sw = new WireCodec.Writer(256);
        for (String s : samples) {
            sw.putBytes(s);
        }
        final byte[] rawArr = new byte[] { 1, 2, 3, 4 };
        sw.putBytes(rawArr);
        final WireCodec.Reader sr = new WireCodec.Reader(sw.toByteArray());
        for (String s : samples) {
            final byte[] expected = s.getBytes(StandardCharsets.UTF_8);
            c.that(Arrays.equals(sr.readBytes(), expected), "putBytes(String) matches UTF-8 for: " + s.length());
        }
        c.that(Arrays.equals(sr.readBytes(), rawArr), "putBytes(byte[]) round-trip");
        sr.requireEnd();

        c.that(WireCodec.rawBytes(rawArr) == rawArr, "rawBytes(byte[]) zero-copy identity");
        for (String s : samples) {
            c.that(Arrays.equals(WireCodec.rawBytes(s), s.getBytes(StandardCharsets.UTF_8)), "rawBytes(CharSequence)");
            final byte[] opt = WireCodec.encodeOptRawBytes(s);
            final byte[] expected = s.getBytes(StandardCharsets.UTF_8);
            c.eq(opt.length, 1 + expected.length, "encodeOptRawBytes(String) len");
            c.eq(opt[0], (byte) 1, "encodeOptRawBytes(String) tag");
            c.that(Arrays.equals(Arrays.copyOfRange(opt, 1, opt.length), expected), "encodeOptRawBytes payload");
        }
        c.that(Arrays.equals(WireCodec.encodeOptRawBytes((String) null), new byte[] { 0 }), "encodeOptRawBytes(null)");

        // A lone surrogate is rejected, never folded into U+FFFD or '?': two keys must not collide.
        for (String bad : new String[] { "\uD800", "x\uDC00", "\uDC00\uD800" }) {
            c.throwsA(BinCodecException.class, () -> new WireCodec.Writer(16).putBytes(bad), "putBytes lone surrogate");
            c.throwsA(BinCodecException.class, () -> WireCodec.rawBytes(bad), "rawBytes lone surrogate");
            c.throwsA(BinCodecException.class, () -> DirectArgs.current().stage(bad), "stage lone surrogate");
        }
        DirectArgs.current().release(0);

        final DirectArgs args = DirectArgs.current();
        final int outer = args.mark();
        final String big = "é".repeat(DirectScratch.MAX_RETAINED_BYTES); // over the retained cap
        for (String s : new String[] { "", ascii, utf8Emoji, embeddedNul, big }) {
            final byte[] expected = s.getBytes(StandardCharsets.UTF_8);
            final ByteBuffer fromStr = args.stage(s);
            final ByteBuffer fromBytes = args.stage(expected);
            c.that(fromStr.isDirect() && fromStr.position() == 0, "stage(String) is a direct buffer at 0");
            c.eq(fromStr.limit(), expected.length, "stage(String) limit");
            c.that(Arrays.equals(WireCodec.copyRemaining(fromStr), expected), "stage(String) content");
            c.that(Arrays.equals(WireCodec.copyRemaining(fromBytes), expected), "stage(byte[]) content");
            args.release(outer);
        }
        // Every length and width, through both the roomy one-pass path and the measured growth path,
        // for String and for any other CharSequence.
        for (String unit : new String[] { "a", "é", "世", "🚀", "a世🚀é" }) {
            for (int n : new int[] { 1, 7, 16, 33, 200, 5000 }) {
                final String text = unit.repeat(n);
                final byte[] expected = text.getBytes(StandardCharsets.UTF_8);
                final WireCodec.Writer grow = new WireCodec.Writer(16);
                for (CharSequence s : new CharSequence[] { text, text, new StringBuilder(text) }) {
                    grow.clear();
                    grow.putU32(0xDECAFBAD);
                    grow.putStr(s);
                    grow.putU8(7);
                    final WireCodec.Reader back = new WireCodec.Reader(grow.toByteArray());
                    c.eq(back.readU32(), 0xDECAFBAD, "putStr leaves earlier bytes");
                    c.that(Arrays.equals(back.readBytes(), expected), "putStr content");
                    c.eq(back.readU8(), 7, "putStr leaves the end in place");
                    c.that(Arrays.equals(WireCodec.copyRemaining(args.stage(s)), expected), "stage content");
                    args.release(outer);
                }
            }
        }
        // A nested call (synchronous callback) stages above the outer call's borrowed bytes.
        final ByteBuffer outerKey = args.stage("outer-key");
        for (int depth = 0; depth < 12; depth++) args.stage("nested-" + depth);
        c.that(Arrays.equals(WireCodec.copyRemaining(outerKey), "outer-key".getBytes(StandardCharsets.UTF_8)),
                "nested stages leave the outer argument intact");
        args.release(outer);
        c.that(args.stage("reused") == outerKey, "release makes the first buffer reusable");
        args.release(outer);

        // Zero-allocation steady-state guard on JVM (0 bytes allocated in both Writer and DirectArgs).
        if (Alloc.supported()) {
            final WireCodec.Writer reuse = new WireCodec.Writer(512);
            final byte[] asciiBytes = ascii.getBytes(StandardCharsets.UTF_8);
            // Warm up JIT + scratch buffers
            for (int i = 0; i < 2000; i++) {
                reuse.clear();
                reuse.putBytes(asciiBytes);
                reuse.putBytes(ascii);
                reuse.putBytes(utf8Emoji);
                args.stage(asciiBytes);
                args.stage(ascii);
                args.stage(utf8Emoji);
                args.release(outer);
            }
            final long writerBytesAlloc = Alloc.bytes(() -> {
                for (int i = 0; i < 512; i++) {
                    reuse.clear();
                    reuse.putBytes(asciiBytes);
                }
            });
            final long writerStrAlloc = Alloc.bytes(() -> {
                for (int i = 0; i < 512; i++) {
                    reuse.clear();
                    reuse.putBytes(ascii);
                    reuse.putBytes(utf8Emoji);
                }
            });
            final long scratchBytesAlloc = Alloc.bytes(() -> {
                for (int i = 0; i < 512; i++) {
                    args.stage(asciiBytes);
                    args.release(outer);
                }
            });
            final long scratchStrAlloc = Alloc.bytes(() -> {
                for (int i = 0; i < 512; i++) {
                    args.stage(ascii);
                    args.stage(utf8Emoji);
                    args.release(outer);
                }
            });
            c.eq(writerBytesAlloc, 0L, "WireCodec.Writer.putBytes(byte[]) steady-state 0 alloc");
            c.eq(writerStrAlloc, 0L, "WireCodec.Writer.putBytes(String) steady-state 0 alloc");
            c.eq(scratchBytesAlloc, 0L, "DirectArgs.stage(byte[]) steady-state 0 alloc");
            c.eq(scratchStrAlloc, 0L, "DirectArgs.stage(String) steady-state 0 alloc");
        }
    }
}
