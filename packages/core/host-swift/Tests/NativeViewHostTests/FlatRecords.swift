import CNvHostTestABI
import NativeViewHost
import XCTest

/// The generated flat record readers against the verdicts and values of the Rust reader.
final class FlatRecordTests: XCTestCase {
    /// `HEX` or `HEX+HEX*N` (the second part N times).
    private func blob(_ text: Substring) -> [UInt8] {
        let parts = text.split(separator: "+", omittingEmptySubsequences: false)
        var out = Golden.fromHex(String(parts[0]))
        if parts.count == 2 {
            let repeated = parts[1].split(separator: "*")
            let unit = Golden.fromHex(String(repeated[0]))
            for _ in 0..<Int(repeated[1])! { out.append(contentsOf: unit) }
        }
        return out
    }

    private func words(_ text: Substring) -> [UInt32]? {
        if text == "reject" { return nil }
        let bytes = blob(text)
        return bytes.withUnsafeBytes { raw in (0..<raw.count / 4).map { raw.leU32(word: $0) } }
    }

    func testVectors() {
        for record in flatRecordVectors {
            XCTAssertGreaterThan(record.vectors.count, 50)
            XCTAssertEqual(record.resourceKind, Key64.of(record.kind))
            for line in record.vectors {
                let parts = line.split(separator: "|", omittingEmptySubsequences: false)
                // One byte off any alignment.
                let shifted = [0] + blob(parts[1])
                let read = shifted.withUnsafeBytes { record.read(UnsafeRawBufferPointer(rebasing: $0.dropFirst())) }
                XCTAssertEqual(read, words(parts[2]), "\(record.kind): \(parts[0])")
            }
        }
    }

    func testShadowsRoundTripWithinTheirBounds() {
        let shadows = [
            NvBoxShadow(offsetX: 0, offsetY: 6, blurRadius: 16, spreadRadius: 2, color: Rgba(r: 0, g: 0, b: 0, a: 80)),
            NvBoxShadow(offsetX: -2, offsetY: 1, blurRadius: 4, spreadRadius: -1, color: Rgba(packed: 7), inset: true),
        ]
        NvBoxShadowsView.encode(shadows).withUnsafeBytes { raw in
            let view = NvBoxShadowsView.decode(raw)
            XCTAssertEqual(view?.shadows, shadows)
            for i in [-1, 2, Int.min, Int.max] { XCTAssertEqual(view?.shadow(i), NvBoxShadow(), "shadow \(i) reads zero") }
        }
        let huge = NvBoxShadow(offsetX: 1e9, offsetY: -1e9, blurRadius: 1e6, spreadRadius: -1e30, color: Rgba(packed: 7))
        NvBoxShadowsView.encode([huge]).withUnsafeBytes { raw in
            XCTAssertEqual(
                NvBoxShadowsView.decode(raw)?.shadows,
                [NvBoxShadow(offsetX: 4096, offsetY: -4096, blurRadius: 256, spreadRadius: -4096, color: Rgba(packed: 7))]
            )
        }
    }

    func testBlendModes() {
        XCTAssertEqual(NvBlendMode.allCases.map(\.rawValue), Array(0...16))
    }

    func testStageValuesOutsideTheirRangeReadZero() {
        var words = [UInt32](repeating: 0, count: 26)
        words[1] = 1
        words[2] = 4
        words[4] = 1
        for k in 0..<20 { words[5 + k] = Float(k + 1).bitPattern }
        words.withUnsafeBytes { raw in
            let filter = NvFilterListView.decode(raw)
            XCTAssertEqual(filter?.stageF(0, 0), 1)
            XCTAssertEqual(filter?.stageF(0, 19), 20)
            for k in [-1, 20, Int.min, Int.max] { XCTAssertEqual(filter?.stageF(0, k), 0, "value \(k)") }
            for i in [-1, 1, Int.min, Int.max] {
                XCTAssertEqual(filter?.stageF(i, 0), 0, "stage \(i)")
                XCTAssertEqual(filter?.stage(i), NvFilterStage(), "stage \(i)")
            }
        }
    }

    func testReadingAllocatesNothing() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let inputs = flatRecordVectors.flatMap { record in
            record.vectors.map { blob($0.split(separator: "|", omittingEmptySubsequences: false)[1]) }
        }
        var seen: UInt64 = 0
        func readAll() {
            for bytes in inputs {
                bytes.withUnsafeBytes { raw in
                    if let m = NvMaskImageView.decode(raw) {
                        seen &+= UInt64(m.uriBytes.count)
                        for i in 0..<Int(m.stopCount) { seen &+= UInt64(m.stop(i).color.packed) }
                    }
                    if let s = NvBoxShadowsView.decode(raw) {
                        for i in 0..<Int(s.shadowCount) { seen &+= UInt64(s.shadow(i).color.packed) }
                    }
                    if let f = NvFilterListView.decode(raw) {
                        for i in 0..<Int(f.stageCount) { seen &+= UInt64(f.stage(i).kind) &+ UInt64(f.stageF(i, 0).bitPattern) }
                    }
                }
            }
        }
        readAll()
        guard nv_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc hook on this platform") }
        readAll()
        let allocs = nv_test_alloc_count_end()  // before the assertion, which allocates
        XCTAssertEqual(allocs, 0)
        XCTAssertGreaterThan(seen, 0)
        #endif
    }
}
