import CNvAbi
import CNvHostTestABI
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private func measureAllocs(_ body: () throws -> Void) rethrows -> Int64? {
    guard nv_test_alloc_count_begin() != 0 else { return nil }
    do {
        try body()
    } catch {
        _ = nv_test_alloc_count_end()
        throw error
    }
    return nv_test_alloc_count_end()
}

/// Zero-allocation guards and before/after benchmarks for Swift Direct-FFI sinks, `WireReader`,
/// `DirectWireOptionAsyncRegistry`, and borrowed scene resource decoders (audit findings #14 & #36).
final class DirectZeroAllocTests: XCTestCase {
    func testWithDirectBytesEnforcesDelta21Matrix() {
        // 1. Single-shot delivery with borrowed UTF-8 decode (`withDirectStringBytes`)
        let payload: [UInt8] = Array("hello-direct-borrow".utf8)
        let (rc, state, decoded, badUtf8) = withDirectStringBytes { cb, ctx in
            payload.withUnsafeBufferPointer { p in
                cb(ctx, p.baseAddress, p.count)
            }
            return Int32(0)
        }
        XCTAssertEqual(rc, 0)
        XCTAssertTrue(state.called)
        XCTAssertFalse(state.violated)
        XCTAssertFalse(badUtf8)
        XCTAssertEqual(decoded, "hello-direct-borrow")

        // 2. Duplicate delivery marks violated and does not re-invoke consumer
        var calls = 0
        let (_, dup) = withDirectBytes(state: &calls, onBytes: { st, _, _ in
            st!.assumingMemoryBound(to: Int.self).pointee += 1
        }) { cb, ctx in
            payload.withUnsafeBufferPointer { p in
                cb(ctx, p.baseAddress, p.count)
                cb(ctx, p.baseAddress, p.count)
            }
            return Int32(0)
        }
        XCTAssertTrue(dup.called)
        XCTAssertTrue(dup.violated)
        XCTAssertEqual(calls, 1)

        // 3. Re-entrant delivery marks violated
        final class ReentrantBox {
            var calls = 0
            var cb: (@convention(c) (UnsafeMutableRawPointer?, UnsafePointer<UInt8>?, Int) -> Void)?
            var ctx: UnsafeMutableRawPointer?
        }
        let rBox = ReentrantBox()
        var rPtr = Unmanaged.passUnretained(rBox).toOpaque()
        let (_, reentrant) = withDirectBytes(state: &rPtr, onBytes: { st, _, _ in
            let raw = st!.assumingMemoryBound(to: UnsafeMutableRawPointer.self).pointee
            let box = Unmanaged<ReentrantBox>.fromOpaque(raw).takeUnretainedValue()
            box.calls += 1
            if let cb = box.cb, let ctx = box.ctx {
                cb(ctx, nil, 0)
            }
        }) { cb, ctx in
            rBox.cb = cb
            rBox.ctx = ctx
            cb(ctx, nil, 0)
            return Int32(0)
        }
        XCTAssertTrue(reentrant.called)
        XCTAssertTrue(reentrant.violated)
        XCTAssertEqual(rBox.calls, 1)

        // 4. Non-zero length with nil pointer or negative length marks violated
        let (_, badPtr) = withDirectDiscardBytes { cb, ctx in
            cb(ctx, nil, 4)
            return Int32(0)
        }
        XCTAssertFalse(badPtr.called)
        XCTAssertTrue(badPtr.violated)

        let (_, negLen) = withDirectDiscardBytes { cb, ctx in
            cb(ctx, nil, -1)
            return Int32(0)
        }
        XCTAssertFalse(negLen.called)
        XCTAssertTrue(negLen.violated)
    }

    func testWithDirectBufferedBytesInlineAndHeapFallbackWithPrefix() {
        // Inline stack fast path (<= 511 bytes with prefix 1)
        let small: [UInt8] = Array("small-payload".utf8)
        let smallOut: [UInt8] = withDirectBufferedBytes(prefix: 1, { cb, ctx in
            small.withUnsafeBufferPointer { cb(ctx, $0.baseAddress, $0.count) }
            return Int32(0)
        }, finish: { rc, state, buf in
            XCTAssertEqual(rc, 0)
            XCTAssertTrue(state.called)
            XCTAssertFalse(state.violated)
            return Array(buf)
        })
        XCTAssertEqual(smallOut, [1] + small)

        // Exact boundary: 511 bytes + 1 prefix = 512 bytes (inline stack)
        let boundary = [UInt8](repeating: 0xAB, count: 511)
        let boundaryOut: [UInt8] = withDirectBufferedBytes(prefix: 1, { cb, ctx in
            boundary.withUnsafeBufferPointer { cb(ctx, $0.baseAddress, $0.count) }
            return Int32(0)
        }, finish: { _, state, buf in
            XCTAssertTrue(state.called && !state.violated)
            return Array(buf)
        })
        XCTAssertEqual(boundaryOut.count, 512)
        XCTAssertEqual(boundaryOut[0], 1)
        XCTAssertEqual(boundaryOut[511], 0xAB)

        // Heap overflow path (> 512 bytes total)
        let large = (0..<2048).map { UInt8($0 & 0xFF) }
        let largeOut: [UInt8] = withDirectBufferedBytes(prefix: 0, { cb, ctx in
            large.withUnsafeBufferPointer { cb(ctx, $0.baseAddress, $0.count) }
            return Int32(0)
        }, finish: { _, state, buf in
            XCTAssertTrue(state.called && !state.violated)
            return Array(buf)
        })
        XCTAssertEqual(largeOut.count, 2049)
        XCTAssertEqual(largeOut[0], 0)
        XCTAssertEqual(Array(largeOut.dropFirst()), large)

        // Empty payload with prefix 1 yields [1]; without prefix yields []
        let emptyPrefixed: [UInt8] = withDirectBufferedBytes(prefix: 1, { cb, ctx in
            cb(ctx, nil, 0)
            return Int32(0)
        }, finish: { _, _, buf in Array(buf) })
        XCTAssertEqual(emptyPrefixed, [1])

        let emptyPlain: [UInt8] = withDirectBufferedBytes(prefix: nil, { cb, ctx in
            cb(ctx, nil, 0)
            return Int32(0)
        }, finish: { _, _, buf in Array(buf) })
        XCTAssertEqual(emptyPlain, [])
    }

    func testWireReaderRawBufferAndBorrowedResourceDecoders() throws {
        var w = WireWriter()
        w.putU32(0xDEAD_BEEF)
        w.putI64(-123_456_789)
        try w.putBytes([10, 20, 30, 40])
        try w.putStr("borrowed-utf8")

        try w.bytes.withUnsafeBytes { raw in
            var r = WireReader(unsafeRawBuffer: raw)
            XCTAssertEqual(try r.readU32(), 0xDEAD_BEEF)
            XCTAssertEqual(try r.readI64(), -123_456_789)
            let sum: Int = try r.withReadBytes { slice in
                XCTAssertEqual(slice.count, 4)
                return Int(slice[0]) + Int(slice[1]) + Int(slice[2]) + Int(slice[3])
            }
            XCTAssertEqual(sum, 100)
            XCTAssertEqual(try r.readStr(), "borrowed-utf8")
            try r.requireEnd()
        }

        // Borrowed UnsafeRawBufferPointer opt-raw helpers
        let optStr = nvEncodeOptRawStr("hello-opt")
        try optStr.withUnsafeBytes { raw in
            XCTAssertEqual(try nvDecodeOptRawStr(raw), "hello-opt")
        }
        try [UInt8(0)].withUnsafeBytes { raw in
            XCTAssertNil(try nvDecodeOptRawStr(raw))
            XCTAssertNil(try nvDecodeOptRawBytes(raw))
        }
        let optBytes = nvEncodeOptRawBytes([1, 2, 3])
        try optBytes.withUnsafeBytes { raw in
            XCTAssertEqual(try nvDecodeOptRawBytes(raw), [1, 2, 3])
        }

        // Borrowed scene resource decoders match array decoders
        let solidBytes = NvBackgroundFillView.encodeSolid(Rgba(r: 10, g: 20, b: 30, a: 255))
        solidBytes.withUnsafeBytes { raw in
            XCTAssertEqual(NvBackgroundFillView.decode(raw), .solid(Rgba(r: 10, g: 20, b: 30, a: 255)))
        }
        let shadows = [NvBoxShadow(offsetX: 2, offsetY: 4, blurRadius: 8, spreadRadius: 1, color: Rgba(r: 0, g: 0, b: 0, a: 128))]
        let shadowBytes = NvBoxShadowsView.encode(shadows)
        shadowBytes.withUnsafeBytes { raw in
            XCTAssertEqual(NvBoxShadowsView.decode(raw), shadows)
        }
        let fontSettings = [NvOpenTypeSetting(tag: "wght", value: 650)!]
        let fontBytes = NvFontSettingsView.encode(fontSettings)
        fontBytes.withUnsafeBytes { raw in
            XCTAssertEqual(NvFontSettingsView.decodeSettings(raw, features: false), fontSettings)
        }
    }

    func testDirectWireOptionAsyncRegistryFraming() {
        struct Capture {
            var status: Int32 = -999
            var firstByte: UInt8 = 0xFF
            var length: Int = -1
        }
        let onDone: NvAsyncBytesDone = { ctx, _, status, ptr, len in
            guard let ctx else { return }
            let cap = ctx.assumingMemoryBound(to: Capture.self)
            cap.pointee.status = status
            cap.pointee.length = len
            cap.pointee.firstByte = (len > 0 && ptr != nil) ? ptr![0] : 0xFF
        }

        // 1. okNone -> [0]
        var capNone = Capture()
        withUnsafeMutablePointer(to: &capNone) { ptr in
            DirectWireOptionAsyncRegistry.shared.insert(requestId: 9001, onDone: onDone, doneCtx: UnsafeMutableRawPointer(ptr))
            DirectWireOptionAsyncRegistry.trampoline(nil, 9001, ModStatus.okNone.rawValue, nil, 0)
        }
        XCTAssertEqual(capNone.status, ModStatus.ok.rawValue)
        XCTAssertEqual(capNone.length, 1)
        XCTAssertEqual(capNone.firstByte, 0)

        // 2. ok (<= 511 B) -> [1, payload...]
        var capOk = Capture()
        let body: [UInt8] = Array("async-reply-payload".utf8)
        withUnsafeMutablePointer(to: &capOk) { ptr in
            DirectWireOptionAsyncRegistry.shared.insert(requestId: 9002, onDone: onDone, doneCtx: UnsafeMutableRawPointer(ptr))
            body.withUnsafeBufferPointer { b in
                DirectWireOptionAsyncRegistry.trampoline(nil, 9002, ModStatus.ok.rawValue, b.baseAddress, b.count)
            }
        }
        XCTAssertEqual(capOk.status, ModStatus.ok.rawValue)
        XCTAssertEqual(capOk.length, 1 + body.count)
        XCTAssertEqual(capOk.firstByte, 1)

        // 3. ok (> 511 B) -> heap fallback [1, payload...]
        var capBig = Capture()
        let big = [UInt8](repeating: 0x5A, count: 1024)
        withUnsafeMutablePointer(to: &capBig) { ptr in
            DirectWireOptionAsyncRegistry.shared.insert(requestId: 9003, onDone: onDone, doneCtx: UnsafeMutableRawPointer(ptr))
            big.withUnsafeBufferPointer { b in
                DirectWireOptionAsyncRegistry.trampoline(nil, 9003, ModStatus.ok.rawValue, b.baseAddress, b.count)
            }
        }
        XCTAssertEqual(capBig.status, ModStatus.ok.rawValue)
        XCTAssertEqual(capBig.length, 1025)
        XCTAssertEqual(capBig.firstByte, 1)
    }

    func testZeroAllocationGuardsInRelease() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        // 1. WireReader(unsafeRawBuffer:) scalar + withReadBytes decoding -> 0 allocs
        var w = WireWriter()
        w.putU32(42)
        w.putI64(999_999)
        w.putF64(3.14159)
        try w.putBytes([1, 2, 3, 4, 5, 6, 7, 8])
        let wireData = w.bytes

        var sinkSum: UInt64 = 0
        try wireData.withUnsafeBytes { raw in
            // Warm up
            var r0 = WireReader(unsafeRawBuffer: raw)
            _ = try r0.readU32()
            let allocs = try measureAllocs {
                for _ in 0..<256 {
                    var r = WireReader(unsafeRawBuffer: raw)
                    sinkSum &+= UInt64(try r.readU32())
                    sinkSum &+= UInt64(bitPattern: try r.readI64())
                    sinkSum &+= (try r.readF64()).bitPattern
                    sinkSum &+= UInt64(try r.withReadBytes { $0.count })
                    try r.requireEnd()
                }
            }
            XCTAssertEqual(allocs, 0, "WireReader(unsafeRawBuffer:) scalar + borrowed bytes must do 0 heap allocs")
        }

        // 2. withDirectBytes + withDirectDiscardBytes + withDirectStringBytes(unused) + withDirectBufferedBytes(<= 511 B with prefix) -> 0 allocs
        let payload = [UInt8](repeating: 0x33, count: 128)
        let sinkAllocs = measureAllocs {
            payload.withUnsafeBufferPointer { src in
                for _ in 0..<256 {
                    let (_, s1) = withDirectBytes(state: &sinkSum, onBytes: { st, _, len in
                        st!.assumingMemoryBound(to: UInt64.self).pointee &+= UInt64(len)
                    }) { cb, ctx in
                        cb(ctx, src.baseAddress, src.count)
                        return Int32(0)
                    }
                    if s1.called { sinkSum &+= 1 }

                    let (_, sDiscard) = withDirectDiscardBytes { cb, ctx in
                        cb(ctx, src.baseAddress, src.count)
                        return Int32(0)
                    }
                    if sDiscard.called { sinkSum &+= 1 }

                    let (_, sErrUnused, _, _) = withDirectStringBytes { _, _ in
                        return Int32(0)
                    }
                    if !sErrUnused.called { sinkSum &+= 1 }

                    let len: Int = withDirectBufferedBytes(prefix: 1, { cb, ctx in
                        cb(ctx, src.baseAddress, src.count)
                        return Int32(0)
                    }, finish: { _, st, buf in
                        st.called ? buf.count : 0
                    })
                    sinkSum &+= UInt64(len)
                }
            }
        }
        XCTAssertEqual(sinkAllocs, 0, "withDirectBytes, withDirectDiscardBytes, unused withDirectStringBytes, and withDirectBufferedBytes(<=511 B) must do 0 heap allocs")

        // 3. DirectWireOptionAsyncRegistry.trampoline (okNone + ok <= 511 B) -> 0 allocs on trampoline itself
        var doneCount: Int = 0
        let onDone: NvAsyncBytesDone = { ctx, _, _, ptr, len in
            guard let ctx else { return }
            let p = ctx.assumingMemoryBound(to: Int.self)
            p.pointee &+= len + Int(ptr?[0] ?? 0)
        }
        // Pre-insert entries outside measured region so dictionary growth isn't counted
        let iters = 128
        withUnsafeMutablePointer(to: &doneCount) { countPtr in
            let rawPtr = UnsafeMutableRawPointer(countPtr)
            for i in 0..<iters {
                DirectWireOptionAsyncRegistry.shared.insert(requestId: UInt64(50_000 + i), onDone: onDone, doneCtx: rawPtr)
                DirectWireOptionAsyncRegistry.shared.insert(requestId: UInt64(60_000 + i), onDone: onDone, doneCtx: rawPtr)
            }
            let regAllocs = measureAllocs {
                payload.withUnsafeBufferPointer { src in
                    for i in 0..<iters {
                        DirectWireOptionAsyncRegistry.trampoline(nil, UInt64(50_000 + i), ModStatus.okNone.rawValue, nil, 0)
                        DirectWireOptionAsyncRegistry.trampoline(nil, UInt64(60_000 + i), ModStatus.ok.rawValue, src.baseAddress, src.count)
                    }
                }
            }
            XCTAssertEqual(regAllocs, 0, "DirectWireOptionAsyncRegistry.trampoline (okNone + <=511 B ok) must do 0 heap allocs")
        }

        // 4. NvBackgroundFillView.decode(.solid / .wideSolid) over UnsafeRawBufferPointer -> 0 allocs
        let solidBytes = NvBackgroundFillView.encodeSolid(Rgba(r: 255, g: 128, b: 64, a: 255))
        let fillAllocs = measureAllocs {
            solidBytes.withUnsafeBytes { raw in
                for _ in 0..<256 {
                    if case let .solid(c) = NvBackgroundFillView.decode(raw) {
                        sinkSum &+= UInt64(c.packed)
                    }
                }
            }
        }
        XCTAssertEqual(fillAllocs, 0, "NvBackgroundFillView.decode(.solid) over UnsafeRawBufferPointer must do 0 heap allocs")

        // 5. Before/After micro-benchmark (prints exact allocs & ns/op when running release tests)
        let benchIters = 10_000
        let msg = [UInt8](repeating: 0x41, count: 128)
        let optWireMsg: [UInt8] = [1] + msg

        // #14a: WireReader + OptRawStr (legacy Array copy vs borrowed UnsafeBufferPointer)
        var t0 = DispatchTime.now().uptimeNanoseconds
        let beforeOptAllocs = measureAllocs {
            optWireMsg.withUnsafeBufferPointer { raw in
                for _ in 0..<benchIters {
                    let copied = Array(raw)
                    let tail = Array(copied[1...])
                    if Utf8.isValid(tail) { sinkSum &+= UInt64(tail.count) }
                }
            }
        } ?? -1
        let beforeOptNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        t0 = DispatchTime.now().uptimeNanoseconds
        let afterOptAllocs = measureAllocs {
            optWireMsg.withUnsafeBufferPointer { raw in
                for _ in 0..<benchIters {
                    if raw.count > 1, raw[0] == 1 {
                        let tail = UnsafeBufferPointer(rebasing: raw[1...])
                        if Utf8.isValid(UnsafeRawBufferPointer(tail)) { sinkSum &+= UInt64(tail.count) }
                    }
                }
            }
        } ?? -1
        let afterOptNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        // #14b: Sync NvBytesSink + Opt framing (legacy DirectBytesSinkCollector + _framed vs withDirectBufferedBytes(prefix: 1))
        t0 = DispatchTime.now().uptimeNanoseconds
        let beforeSinkAllocs = measureAllocs {
            msg.withUnsafeBufferPointer { src in
                for _ in 0..<benchIters {
                    let c = DirectBytesSinkCollector()
                    directBytesSinkTrampoline(Unmanaged.passUnretained(c).toOpaque(), src.baseAddress, src.count)
                    var framed: [UInt8] = [1]
                    framed.append(contentsOf: c.bytes)
                    sinkSum &+= UInt64(framed.count)
                }
            }
        } ?? -1
        let beforeSinkNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        t0 = DispatchTime.now().uptimeNanoseconds
        let afterSinkAllocs = measureAllocs {
            msg.withUnsafeBufferPointer { src in
                for _ in 0..<benchIters {
                    let n: Int = withDirectBufferedBytes(prefix: 1, { cb, ctx in
                        cb(ctx, src.baseAddress, src.count)
                        return Int32(0)
                    }, finish: { _, _, buf in buf.count })
                    sinkSum &+= UInt64(n)
                }
            }
        } ?? -1
        let afterSinkNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        // #36: Async Opt prefix framing (legacy [UInt8] reserveCapacity+append vs withPrefixedBytes)
        t0 = DispatchTime.now().uptimeNanoseconds
        let beforeAsyncAllocs = measureAllocs {
            msg.withUnsafeBufferPointer { src in
                for _ in 0..<benchIters {
                    var framed = [UInt8]()
                    framed.reserveCapacity(1 + src.count)
                    framed.append(1)
                    framed.append(contentsOf: src)
                    framed.withUnsafeBufferPointer { sinkSum &+= UInt64($0.count) }
                }
            }
        } ?? -1
        let beforeAsyncNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        t0 = DispatchTime.now().uptimeNanoseconds
        let afterAsyncAllocs = measureAllocs {
            msg.withUnsafeBufferPointer { src in
                for _ in 0..<benchIters {
                    withPrefixedBytes(1, ptr: src.baseAddress, len: src.count) { _, n in
                        sinkSum &+= UInt64(n)
                    }
                }
            }
        } ?? -1
        let afterAsyncNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        XCTAssertGreaterThan(sinkSum, 0)
        XCTAssertEqual(afterOptAllocs, 0)
        XCTAssertEqual(afterSinkAllocs, 0)
        XCTAssertEqual(afterAsyncAllocs, 0)

        // 6. WireBytes zero-copy + zero-alloc guard & string-vs-bytes latency benchmark.
        let keyBytes: [UInt8] = Array("account:alice:session:0123456789abcdef".utf8)
        let keyString = String(repeating: "a", count: 16) + ":alice:session:0123456789abcdef" // heap-backed native UTF-8 String
        let keySub: Substring = keyString.dropFirst(4)
        let keyData = Data(keyBytes)

        var wbWriter = WireWriter(capacity: 1024)
        let wireBytesAllocs = try measureAllocs {
            for _ in 0..<256 {
                wbWriter.clear()
                try wbWriter.putBytes(keyBytes)
                try wbWriter.putBytes(keyString)
                try wbWriter.putBytes(keySub)
                try wbWriter.putBytes(keyData)
                sinkSum &+= UInt64(wbWriter.bytes.count)
            }
        }
        XCTAssertEqual(wireBytesAllocs, 0, "WireWriter.putBytes([UInt8]/String/Substring/Data) into pre-reserved buffer must do 0 heap allocs")

        let borrowBytesAllocs = measureAllocs {
            for _ in 0..<256 {
                let n1 = keyBytes.withWireByteBuffer { $0.count }
                let n2 = keyString.withWireByteBuffer { $0.count }
                let n3 = keySub.withWireByteBuffer { $0.count }
                sinkSum &+= UInt64(n1 + n2 + n3)
            }
        }
        XCTAssertEqual(borrowBytesAllocs, 0, "withWireByteBuffer on [UInt8]/String/Substring must do 0 heap allocs")

        t0 = DispatchTime.now().uptimeNanoseconds
        let putBytesArrAllocs = try measureAllocs {
            for _ in 0..<benchIters {
                wbWriter.clear()
                try wbWriter.putBytes(keyBytes)
                sinkSum &+= UInt64(wbWriter.bytes.count)
            }
        } ?? -1
        let putBytesArrNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        t0 = DispatchTime.now().uptimeNanoseconds
        let putBytesStrAllocs = try measureAllocs {
            for _ in 0..<benchIters {
                wbWriter.clear()
                try wbWriter.putBytes(keyString)
                sinkSum &+= UInt64(wbWriter.bytes.count)
            }
        } ?? -1
        let putBytesStrNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

        XCTAssertEqual(putBytesArrAllocs, 0)
        XCTAssertEqual(putBytesStrAllocs, 0)

        print(
            """
            [S6-BENCH] #14a OptRawStr(128B): before=\(beforeOptAllocs)/\(benchIters) allocs (\(String(format: "%.1f", beforeOptNs)) ns/op) -> after=\(afterOptAllocs)/\(benchIters) allocs (\(String(format: "%.1f", afterOptNs)) ns/op)
            [S6-BENCH] #14b SyncSink+OptFrame(128B): before=\(beforeSinkAllocs)/\(benchIters) allocs (\(String(format: "%.1f", beforeSinkNs)) ns/op) -> after=\(afterSinkAllocs)/\(benchIters) allocs (\(String(format: "%.1f", afterSinkNs)) ns/op)
            [S6-BENCH] #36 AsyncOptFrame(128B): before=\(beforeAsyncAllocs)/\(benchIters) allocs (\(String(format: "%.1f", beforeAsyncNs)) ns/op) -> after=\(afterAsyncAllocs)/\(benchIters) allocs (\(String(format: "%.1f", afterAsyncNs)) ns/op)
            [WIREBYTES-BENCH] WireWriter.putBytes([UInt8] \(keyBytes.count)B): \(putBytesArrAllocs)/\(benchIters) allocs (\(String(format: "%.1f", putBytesArrNs)) ns/op) vs String(\(keyString.utf8.count)B): \(putBytesStrAllocs)/\(benchIters) allocs (\(String(format: "%.1f", putBytesStrNs)) ns/op)
            """
        )
        #endif
    }
}
