import NativeViewHost
import XCTest

final class DirectBatchTests: XCTestCase {
    func testWireCodecSecurityCapsAndPatchU32() throws {
        var w = WireWriter()
        w.putU32(0x1122_3344)
        w.putU32(0x0000_0000)
        try w.patchU32(at: 4, 0xAABB_CCDD)
        var r = WireReader(w.bytes)
        XCTAssertEqual(try r.readU32(), 0x1122_3344)
        XCTAssertEqual(try r.readU32(), 0xAABB_CCDD)
        try r.requireEnd()

        XCTAssertThrowsError(try w.patchU32(at: -1, 1))
        XCTAssertThrowsError(try w.patchU32(at: 5, 1))

        // 16 MiB cap on WireReader.readBytes / readStr
        var badLen = WireWriter()
        badLen.putU32(UInt32(wireDefaultMaxBytes + 1))
        var rBytes = WireReader(badLen.bytes)
        XCTAssertThrowsError(try rBytes.readBytes()) { err in
            XCTAssertEqual(err as? WireCodecError, .lenOverflow)
        }
        var rStr = WireReader(badLen.bytes)
        XCTAssertThrowsError(try rStr.readStr()) { err in
            XCTAssertEqual(err as? WireCodecError, .lenOverflow)
        }

        // Depth cap = 64
        var rd = WireReader([])
        for _ in 0..<wireDefaultMaxDepth {
            try rd.enterDepth()
        }
        XCTAssertThrowsError(try rd.enterDepth()) { err in
            XCTAssertEqual(err as? WireCodecError, .depthExceeded)
        }
        rd.leaveDepth()
        try rd.enterDepth()
    }

    func testBatchHeaderValidationAndReplyTable() throws {
        let hash: UInt64 = 0x0123_4567_89AB_CDEF
        var w = WireWriter()
        writeBatchHeader(into: &w, opCount: 2, schemaHash: hash)
        w.putU16(1)
        w.putU16(2)
        let (count, reader) = try readBatchHeader(w.bytes, expectedSchemaHash: hash)
        XCTAssertEqual(count, 2)
        XCTAssertEqual(reader.remaining, 4)

        // Empty buffer short-circuits cleanly
        let (emptyCount, _) = try readBatchHeader([], expectedSchemaHash: hash)
        XCTAssertEqual(emptyCount, 0)

        // Truncated header at every offset 1..<16
        for len in 1..<Int(nvDirectBatchHeaderSize) {
            XCTAssertThrowsError(try readBatchHeader(Array(w.bytes[0..<len]), expectedSchemaHash: hash))
        }

        // Wrong schema hash -> SchemaMismatch
        do {
            _ = try readBatchHeader(w.bytes, expectedSchemaHash: hash ^ 1)
            XCTFail("expected schema mismatch")
        } catch let err {
            XCTAssertEqual(err.statusCode, ModStatus.schemaMismatch.rawValue)
            XCTAssertNil(err.opIndex)
        }

        // Bad version / flags / reserved / lying opCount
        for (idx, badByte) in [(0, UInt8(2)), (1, UInt8(1)), (2, UInt8(1))] {
            var mut = w.bytes
            mut[idx] = badByte
            XCTAssertThrowsError(try readBatchHeader(mut, expectedSchemaHash: hash))
        }
        var lying = WireWriter()
        writeBatchHeader(into: &lying, opCount: 10, schemaHash: hash)
        lying.putU16(1)
        XCTAssertThrowsError(try readBatchHeader(lying.bytes, expectedSchemaHash: hash))

        // Sticky failed latch on BatchReplyWriter
        var poisoned = BatchReplyWriter()
        XCTAssertThrowsError(try poisoned.writeReply(opcode: 1) { _ throws(WireCodecError) in
            throw .lenOverflow
        })
        XCTAssertThrowsError(try poisoned.finish())

        // Reply writer + trailer table + wrongBatch / opcode mismatch
        var rw = BatchReplyWriter()
        try rw.writeReply(opcode: 1) { w in w.putU32(42) }
        try rw.writeReply(opcode: 2) { w in try w.putStr("hello") }
        let replyBytes = try rw.finish()
        let gen1 = nextBatchGen()
        let gen2 = nextBatchGen()
        XCTAssertNotEqual(gen1, 0)
        XCTAssertNotEqual(gen1, gen2)

        let table = try BatchReplyTable.parse(replyBytes, batchGen: gen1, expectedReplies: 2)
        let tok0 = BatchReplyToken<UInt32>(replyIdx: 0, batchGen: gen1, expectedOpcode: 1) { r throws(WireCodecError) in
            try r.readU32()
        }
        let tok1 = BatchReplyToken<String>(replyIdx: 1, batchGen: gen1, expectedOpcode: 2) { r throws(WireCodecError) in
            try r.readStr()
        }
        XCTAssertEqual(try table.read(tok1), "hello")
        XCTAssertEqual(try table.get(tok0), 42)

        let stale = BatchReplyToken<UInt32>(replyIdx: 0, batchGen: gen2, expectedOpcode: 1) { r throws(WireCodecError) in
            try r.readU32()
        }
        do {
            _ = try table.read(stale)
            XCTFail("expected wrongBatch")
        } catch let err {
            XCTAssertTrue(err.isWrongBatch)
        }

        let badOpcode = BatchReplyToken<UInt32>(replyIdx: 0, batchGen: gen1, expectedOpcode: 9) { r throws(WireCodecError) in
            try r.readU32()
        }
        XCTAssertThrowsError(try table.read(badOpcode))
        XCTAssertThrowsError(try BatchReplyTable.parse(replyBytes, batchGen: gen1, expectedReplies: 3))
        // Zero-copy ArraySlice WireReader with non-zero startIndex + withoutOpIndex()
        var sw = WireWriter()
        sw.putU32(0xDEAD_BEEF)
        sw.putU32(0x1122_3344)
        try sw.putStr("slice")
        var sr = WireReader(sw.bytes[4..<sw.bytes.count])
        XCTAssertEqual(try sr.readU32(), 0x1122_3344)
        XCTAssertEqual(try sr.readStr(), "slice")
        try sr.requireEnd()
        let stripped = BatchError.opFailed(opIndex: 5, status: ModStatus.errMessage.rawValue, detail: "x").withoutOpIndex()
        XCTAssertNil(stripped.opIndex)
        XCTAssertEqual(stripped.statusCode, ModStatus.errMessage.rawValue)
        XCTAssertEqual(stripped.detail, "x")

        XCTAssertTrue(isBatchProtocolStatus(ModStatus.codec.rawValue))
        XCTAssertFalse(isBatchProtocolStatus(ModStatus.notFound.rawValue))
    }

    func testWireBytesConformancesAndPutBytes() throws {
        let arr: [UInt8] = [1, 2, 3]
        let slice: ArraySlice<UInt8> = arr[1..<3]
        let contig: ContiguousArray<UInt8> = [4, 5]
        let data = Data([6, 7])
        let str = "account:alice 🚀 café"
        let sub: Substring = str.dropFirst(8)
        let nulStr = "a\0b"

        var w = WireWriter()
        try w.putBytes("")
        try w.putBytes(str)
        try w.putBytes(sub)
        try w.putBytes(nulStr)
        try w.putBytes(arr)
        try w.putBytes(slice)
        try w.putBytes(contig)
        try w.putBytes(data)
        try arr.withUnsafeBytes { raw in
            try w.putBytes(raw)
        }
        try arr.withUnsafeBufferPointer { buf in
            try w.putBytes(buf)
        }

        var r = WireReader(w.bytes)
        XCTAssertEqual(try r.readBytes(), [])
        XCTAssertEqual(try r.readBytes(), Array(str.utf8))
        XCTAssertEqual(try r.readBytes(), Array(sub.utf8))
        XCTAssertEqual(try r.readBytes(), [0x61, 0x00, 0x62])
        XCTAssertEqual(try r.readBytes(), arr)
        XCTAssertEqual(try r.readBytes(), [2, 3])
        XCTAssertEqual(try r.readBytes(), [4, 5])
        XCTAssertEqual(try r.readBytes(), [6, 7])
        XCTAssertEqual(try r.readBytes(), arr)
        XCTAssertEqual(try r.readBytes(), arr)
        try r.requireEnd()
    }
}
