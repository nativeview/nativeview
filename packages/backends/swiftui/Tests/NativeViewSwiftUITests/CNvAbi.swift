import CNvAbi
import NativeViewHost
import NativeViewSwiftUI
import XCTest

private enum AbiTestFixtures {
    static let surfaceApi: UnsafePointer<NvSurfaceApi> = {
        let ptr = UnsafeMutablePointer<NvSurfaceApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvSurfaceApi(
                create: { sid in UnsafeMutableRawPointer(bitPattern: Int(sid) + 0x1000) },
                destroy: { _ in },
                render: { _, _ in NvBufferSlice(ptr: nil, len: 0) },
                dispatch_events: { _, batch in batch.event_count > 0 ? 1 : 0 },
                poll_work: nil,
                set_wake_callback: nil
            )
        )
        return UnsafePointer(ptr)
    }()

    static let layoutApi: UnsafePointer<NvLayoutApi> = {
        let ptr = UnsafeMutablePointer<NvLayoutApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvLayoutApi(
                measure: { _, constraints in
                    NvIntrinsicSize(width: constraints.min_w + 10, height: constraints.min_h + 20)
                },
                hit_test: { _, _, _, _ in UInt8(NV_GESTURE_CLAIM.rawValue) }
            )
        )
        return UnsafePointer(ptr)
    }()

    static let componentApi: UnsafePointer<NvComponentApi> = {
        let ptr = UnsafeMutablePointer<NvComponentApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvComponentApi(
                set_props: { _, _, count in count > 0 ? 1 : 0 },
                drain_emitted_events: { _ in NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 0) }
            )
        )
        return UnsafePointer(ptr)
    }()

    static let devApi: UnsafePointer<NvDevApi> = {
        let ptr = UnsafeMutablePointer<NvDevApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvDevApi(
                apply_hot_patch: { _, _ in 1 },
                snapshot_state: { _ in NvBufferSlice(ptr: nil, len: 0) },
                restore_state: { _, _ in }
            )
        )
        return UnsafePointer(ptr)
    }()
}

private func fullGetInterface(_ interfaceId: UInt32) -> UnsafeRawPointer? {
    switch interfaceId {
    case UInt32(NV_IFACE_SURFACE):
        return UnsafeRawPointer(AbiTestFixtures.surfaceApi)
    case UInt32(NV_IFACE_LAYOUT):
        return UnsafeRawPointer(AbiTestFixtures.layoutApi)
    case UInt32(NV_IFACE_COMPONENT):
        return UnsafeRawPointer(AbiTestFixtures.componentApi)
    case UInt32(NV_IFACE_DEV):
        return UnsafeRawPointer(AbiTestFixtures.devApi)
    default:
        return nil
    }
}

private func surfaceOnlyGetInterface(_ interfaceId: UInt32) -> UnsafeRawPointer? {
    if interfaceId == UInt32(NV_IFACE_SURFACE) {
        return UnsafeRawPointer(AbiTestFixtures.surfaceApi)
    }
    return nil
}

private func emptyGetInterface(_ interfaceId: UInt32) -> UnsafeRawPointer? {
    nil
}

final class CNvAbiTests: XCTestCase {
    func testAbiConstantsAndMagic() {
        XCTAssertEqual(UInt32(NV_ABI_MAGIC), 0x3230_564E)  // "NV02"
        XCTAssertEqual(UInt32(NV_ABI_VERSION), 1)
        XCTAssertEqual(UInt32(NV_ROOT_NODE_ID), 1)

        XCTAssertEqual(UInt32(NV_IFACE_SURFACE), 8)
        XCTAssertEqual(UInt32(NV_IFACE_LAYOUT), 2)
        XCTAssertEqual(UInt32(NV_IFACE_COMPONENT), 3)
        XCTAssertEqual(UInt32(NV_IFACE_DEV), 4)
    }

    func testGestureDispositionMatchesSwiftOverlay() {
        XCTAssertEqual(UInt8(NV_GESTURE_CLAIM.rawValue), NativeViewSwiftUI.NvGestureDisposition.claim.rawValue)
        XCTAssertEqual(
            UInt8(NV_GESTURE_PASS_THROUGH.rawValue),
            NativeViewSwiftUI.NvGestureDisposition.passThrough.rawValue
        )
        XCTAssertEqual(
            UInt8(NV_GESTURE_DEFER_TO_PARENT.rawValue),
            NativeViewSwiftUI.NvGestureDisposition.deferToParent.rawValue
        )
    }

    func testResolveModuleWithNilResolverReturnsEmptyModule() {
        let module = nv_resolve_module(nil)
        XCTAssertNil(module.surface)
        XCTAssertNil(module.layout)
        XCTAssertNil(module.component)
        XCTAssertNil(module.dev)
    }

    func testResolveModuleWithAllInterfaces() {
        let module = nv_resolve_module(fullGetInterface)
        XCTAssertEqual(module.surface, AbiTestFixtures.surfaceApi)
        XCTAssertEqual(module.layout, AbiTestFixtures.layoutApi)
        XCTAssertEqual(module.component, AbiTestFixtures.componentApi)
        XCTAssertEqual(module.dev, AbiTestFixtures.devApi)

        let handle = module.surface?.pointee.create?(42)
        XCTAssertEqual(handle, UnsafeMutableRawPointer(bitPattern: 42 + 0x1000))

        let constraints = NvSizeConstraints(min_w: 10, min_h: 20, max_w: 300, max_h: 400)
        let size = module.layout?.pointee.measure?(handle, constraints)
        XCTAssertEqual(size?.width, 20)
        XCTAssertEqual(size?.height, 40)

        let disposition = module.layout?.pointee.hit_test?(handle, 5, 5, 1)
        XCTAssertEqual(disposition, UInt8(NV_GESTURE_CLAIM.rawValue))
    }

    func testResolveModuleWithMissingOptionalInterfaces() {
        let module = nv_resolve_module(surfaceOnlyGetInterface)
        XCTAssertEqual(module.surface, AbiTestFixtures.surfaceApi)
        XCTAssertNil(module.layout)
        XCTAssertNil(module.component)
        XCTAssertNil(module.dev)
    }

    func testResolveModuleWhenResolverReturnsNilForAllIds() {
        let module = nv_resolve_module(emptyGetInterface)
        XCTAssertNil(module.surface)
        XCTAssertNil(module.layout)
        XCTAssertNil(module.component)
        XCTAssertNil(module.dev)
    }

    func testAbiStructFieldLayout() {
        #if arch(x86_64) || arch(arm64)
        XCTAssertEqual(MemoryLayout<NvStrSlice>.size, 16)
        XCTAssertEqual(MemoryLayout<NvValue>.size, 24)
        XCTAssertEqual(MemoryLayout<NvMapEntry>.size, 40)
        XCTAssertEqual(MemoryLayout<CNvAbi.NvEvent>.size, 64)
        XCTAssertEqual(MemoryLayout<NvEventBatch>.size, 24)
        #endif
    }
}
