import CNvAbi
import CNvSwiftUITestAlloc
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest
@testable import NativeViewSwiftUI

private struct PinnedResource {
    var ptr: UnsafePointer<UInt8>?
    var len: Int = 0
    var kind: UInt64 = 0
}

private nonisolated(unsafe) var gPinnedResource = PinnedResource()
private nonisolated(unsafe) var gPinnedApiStorage = NvRuntimeApi()

private func measureAllocs(_ body: () throws -> Void) rethrows -> Int64? {
    guard nv_swiftui_test_alloc_count_begin() != 0 else { return nil }
    do {
        try body()
    } catch {
        _ = nv_swiftui_test_alloc_count_end()
        throw error
    }
    return nv_swiftui_test_alloc_count_end()
}

/// Zero-copy resource borrow guards and before/after benchmarks for `NvRuntimeSession.withResource`
/// and `NvSceneStore.withFlatResource` (audit finding #12).
final class ResourceZeroCopyTests: XCTestCase {
    override func tearDown() {
        gPinnedResource = PinnedResource()
        MockRuntime.shared.reset()
        super.tearDown()
    }

    private func makePinnedApi() -> UnsafePointer<NvRuntimeApi> {
        gPinnedApiStorage = MockRuntime.api.pointee
        gPinnedApiStorage.resource_payload = { _, id, kindOut, sliceOut in
            guard id == 77, let ptr = gPinnedResource.ptr else {
                return Int32(NvRuntimeError.notFound)
            }
            kindOut?.pointee = gPinnedResource.kind
            sliceOut?.pointee = NvBufferSlice(ptr: ptr, len: gPinnedResource.len)
            return 0
        }
        return withUnsafePointer(to: &gPinnedApiStorage) { $0 }
    }

    func testWithResourceBorrowsInPlaceAndRejectsWrongKind() throws {
        let mock = MockRuntime.shared
        mock.reset()
        _ = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))

        let solid = NvBackgroundFillView.encodeSolid(Rgba(r: 12, g: 34, b: 56, a: 255))
        let session = try NvRuntimeSession(api: makePinnedApi())
        let store = NvSceneStore(session: session)
        store.sync()

        try solid.withUnsafeBufferPointer { buf in
            gPinnedResource = PinnedResource(
                ptr: buf.baseAddress,
                len: buf.count,
                kind: NvBackgroundFillView.resourceKind.value
            )
            let expectedAddr = UnsafeRawPointer(buf.baseAddress!)

            // 1. Direct pointer identity proof (0 copies)
            try session.withScene { scene in
                let decoded = try session.withResource(77, kind: NvBackgroundFillView.resourceKind, in: scene) { raw -> NvBackgroundFillView? in
                    XCTAssertEqual(raw.baseAddress, expectedAddr, "withResource must borrow runtime pointer without copying")
                    XCTAssertEqual(raw.count, solid.count)
                    return NvBackgroundFillView.decode(raw)
                } ?? nil
                XCTAssertEqual(decoded, .solid(Rgba(r: 12, g: 34, b: 56, a: 255)))

                // Wrong kind returns nil without invoking body
                let mismatched = try session.withResource(77, kind: NvBoxShape.resourceKind, in: scene) { _ -> Int in
                    XCTFail("wrong kind must not invoke body")
                    return 1
                }
                XCTAssertNil(mismatched)

                // Missing ID throws NOT_FOUND
                XCTAssertThrowsError(try session.withResource(99, kind: NvBackgroundFillView.resourceKind, in: scene) { _ in 1 }) {
                    XCTAssertTrue(($0 as? NvRuntimeError)?.isMissingCapability == true)
                }

                // Store.withFlatResource borrows without populating escaping `flatResources` cache
                let fromStore = store.withFlatResource(77, kind: NvBackgroundFillView.resourceKind, in: scene) { raw -> NvBackgroundFillView? in
                    XCTAssertEqual(raw.baseAddress, expectedAddr)
                    return NvBackgroundFillView.decode(raw)
                } ?? nil
                XCTAssertEqual(fromStore, .solid(Rgba(r: 12, g: 34, b: 56, a: 255)))
                XCTAssertEqual(store.cachedFlatResourceCount, 0, "withFlatResource must not copy into flatResources cache")
            }
        }
    }

    func testWithResourceZeroAllocGuardAndBeforeAfterBenchmark() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let mock = MockRuntime.shared
        mock.reset()
        _ = mock.scene.node(rect: CGRect(x: 0, y: 0, width: 100, height: 100))
        let session = try NvRuntimeSession(api: makePinnedApi())
        let store = NvSceneStore(session: session)
        store.sync()

        let solid = NvBackgroundFillView.encodeSolid(Rgba(r: 200, g: 100, b: 50, a: 255))
        let blob64k = (0..<(64 * 1024)).map { UInt8($0 & 0xFF) }
        var acc: UInt64 = 0

        // 1. Strict 0-alloc guard on `session.withResource` + `store.withFlatResource` + `NvBackgroundFillView.decode`
        try solid.withUnsafeBufferPointer { buf in
            gPinnedResource = PinnedResource(
                ptr: buf.baseAddress,
                len: buf.count,
                kind: NvBackgroundFillView.resourceKind.value
            )
            try session.withScene { scene in
                // Warm up
                _ = try session.withResource(77, kind: NvBackgroundFillView.resourceKind, in: scene) {
                    NvBackgroundFillView.decode($0)
                }
                let allocs = try measureAllocs {
                    for _ in 0..<256 {
                        if let fill = (try session.withResource(77, kind: NvBackgroundFillView.resourceKind, in: scene) {
                            NvBackgroundFillView.decode($0)
                        } ?? nil), case let .solid(rgba) = fill {
                            acc &+= UInt64(rgba.packed)
                        }
                        if let fill = (store.withFlatResource(77, kind: NvBackgroundFillView.resourceKind, in: scene) {
                            NvBackgroundFillView.decode($0)
                        } ?? nil), case let .solid(rgba) = fill {
                            acc &+= UInt64(rgba.packed)
                        }
                    }
                }
                XCTAssertEqual(allocs, 0, "withResource + withFlatResource + NvBackgroundFillView.decode(.solid) must do 0 heap allocs")
            }
        }

        // 2. Before/after benchmark: 64 KiB resource lookup (copying `resource` vs borrowing `withResource`)
        let benchIters = 4_000
        let blobKind = Key64(0xB10B)
        try blob64k.withUnsafeBufferPointer { buf in
            gPinnedResource = PinnedResource(ptr: buf.baseAddress, len: buf.count, kind: blobKind.value)
            try session.withScene { scene in
                var t0 = DispatchTime.now().uptimeNanoseconds
                let beforeAllocs = try measureAllocs {
                    for _ in 0..<benchIters {
                        let res = try session.resource(77, in: scene)
                        acc &+= UInt64(res.bytes[0]) &+ UInt64(res.bytes[res.bytes.count - 1])
                    }
                } ?? -1
                let beforeNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

                t0 = DispatchTime.now().uptimeNanoseconds
                let afterAllocs = try measureAllocs {
                    for _ in 0..<benchIters {
                        let v = try session.withResource(77, kind: blobKind, in: scene) { raw -> UInt64 in
                            UInt64(raw[0]) &+ UInt64(raw[raw.count - 1])
                        } ?? 0
                        acc &+= v
                    }
                } ?? -1
                let afterNs = Double(DispatchTime.now().uptimeNanoseconds - t0) / Double(benchIters)

                XCTAssertGreaterThan(acc, 0)
                XCTAssertEqual(afterAllocs, 0)
                print(
                    "[S6-BENCH] #12 SwiftUI resource(64KiB): before=\(beforeAllocs)/\(benchIters) allocs (\(String(format: "%.1f", beforeNs)) ns/op, 65536 B/op copied) -> after=\(afterAllocs)/\(benchIters) allocs (\(String(format: "%.1f", afterNs)) ns/op, 0 B/op copied)"
                )
            }
        }
        #endif
    }
}
