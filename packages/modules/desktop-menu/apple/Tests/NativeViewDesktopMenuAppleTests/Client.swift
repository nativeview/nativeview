import CNvAbi
import DesktopMenuHybridAbi
import Foundation
import NativeViewDesktopMenuApple
import NativeViewHost
import NativeViewHostAbi
import XCTest

private final class MemoryDesktopMenuProvider: DesktopMenuProvider, @unchecked Sendable {
    private let lock = NSLock()
    var appMenu: [MenuItemSpec] = []
    var windowMenus: [UInt32: [MenuItemSpec]] = [:]
    var trays: [UInt32: TrayIconSpec] = [:]
    var lastContext: ContextMenuRequest?

    func capabilities(surface: NvSurfaceToken) throws -> DesktopMenuCapabilities {
        DesktopMenuCapabilities(
            hasAppMenuBar: true,
            hasWindowMenuBar: true,
            hasNativeContextMenu: true,
            hasSystemTray: true,
            hasTrayTitle: true,
            hasTrayAnchorRect: true,
            hasTraySplitClicks: true
        )
    }

    func setAppMenu(surface: NvSurfaceToken, items: [MenuItemSpec]) throws {
        lock.withLock { appMenu = items }
    }

    func setWindowMenu(surface: NvSurfaceToken, surfaceId: UInt32, items: [MenuItemSpec]) throws {
        lock.withLock { windowMenus[surfaceId] = items }
    }

    func updateItem(surface: NvSurfaceToken, patch: MenuItemPatch) throws {
        try lock.withLock {
            guard let idx = appMenu.firstIndex(where: { $0.id == patch.itemId }) else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            if let label = patch.label { appMenu[idx].label = label }
            if let enabled = patch.enabled { appMenu[idx].enabled = enabled }
            if let checked = patch.checked { appMenu[idx].checked = checked }
        }
    }

    func showContextMenu(surface: NvSurfaceToken, req: ContextMenuRequest) throws {
        guard req.requestId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock { lastContext = req }
    }

    func setTrayIcon(surface: NvSurfaceToken, spec: TrayIconSpec) throws {
        guard spec.trayId != 0 else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        lock.withLock { trays[spec.trayId] = spec }
    }

    func updateTrayIcon(surface: NvSurfaceToken, patch: TrayIconPatch) throws {
        try lock.withLock {
            guard var cur = trays[patch.trayId] else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            if let title = patch.title { cur.title = title }
            if let tooltip = patch.tooltip { cur.tooltip = tooltip }
            if let visible = patch.visible { cur.visible = visible }
            trays[patch.trayId] = cur
        }
    }

    func removeTrayIcon(surface: NvSurfaceToken, trayId: UInt32) throws {
        _ = lock.withLock { trays.removeValue(forKey: trayId) }
    }

    func getTrayAnchorRect(surface: NvSurfaceToken, trayId: UInt32) throws -> TrayAnchorRect? {
        lock.withLock {
            guard trays[trayId] != nil else { return nil }
            return TrayAnchorRect(
                x: 1200,
                y: 0,
                width: 24,
                height: 24,
                scaleFactor: 2,
                displayId: 1,
                barEdge: .top,
                isExact: true
            )
        }
    }
}

private final class WireDesktopMenuTransport: NvServiceTransport, @unchecked Sendable {
    private let lock = NSLock()
    private var nextId: UInt64 = 1
    private var subs: [UInt64: AsyncStream<NvRawHostEvent>.Continuation] = [:]
    let backend = MemoryDesktopMenuProvider()

    var subscriberCount: Int { lock.withLock { subs.count } }

    func emit(eventId: UInt32, payload: [UInt8]) {
        let ev = NvRawHostEvent(
            serviceId: DesktopMenuDirectConstants.serviceId,
            eventId: eventId,
            flags: 0,
            payload: payload
        )
        let list = lock.withLock { Array(subs.values) }
        for cont in list { cont.yield(ev) }
    }

    func finishAll() {
        let list = lock.withLock {
            let v = Array(subs.values)
            subs.removeAll()
            return v
        }
        for cont in list { cont.finish() }
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == DesktopMenuDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let zero = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        var w = WireWriter()
        switch methodId {
        case DesktopMenuDirectConstants.methodCapabilities:
            try backend.capabilities(surface: zero).encodeWire(into: &w)
            return w.bytes
        case DesktopMenuDirectConstants.methodSetTrayIcon:
            var r = WireReader(request)
            let spec = try TrayIconSpec.decodeWire(from: &r)
            try r.requireEnd()
            try backend.setTrayIcon(surface: zero, spec: spec)
            return []
        case DesktopMenuDirectConstants.methodGetTrayAnchorRect:
            var r = WireReader(request)
            let trayId = try r.readU32()
            try r.requireEnd()
            if let rect = try backend.getTrayAnchorRect(surface: zero, trayId: trayId) {
                w.putBool(true)
                try rect.encodeWire(into: &w)
            } else {
                w.putBool(false)
            }
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            let id = self.lock.withLock { () -> UInt64 in
                let i = self.nextId
                self.nextId += 1
                self.subs[i] = cont
                return i
            }
            cont.onTermination = { _ in
                _ = self.lock.withLock { self.subs.removeValue(forKey: id) }
            }
        }
    }
}

final class DesktopMenuClientTests: XCTestCase {
    override func tearDown() {
        NvServiceRegistry.shared.clear()
        super.tearDown()
    }

    func testInProcessAndDefaultRegistry() throws {
        NvServiceRegistry.shared.clear()
        let provider = MemoryDesktopMenuProvider()
        NvServiceRegistry.shared.registerProvider(provider, for: DesktopMenuDirectConstants.serviceId)

        let client = DesktopMenuClient()
        let caps = try client.capabilities()
        XCTAssertTrue(caps.hasAppMenuBar)
        XCTAssertTrue(caps.hasSystemTray)

        let items = [
            MenuItemSpec(id: 1, parentId: 0, kind: .submenu, role: .none, label: "File", accelerator: "", enabled: true, checked: false, radioGroup: 0),
            MenuItemSpec(id: 10, parentId: 1, kind: .action, role: .none, label: "Save", accelerator: "CmdOrCtrl+S", enabled: true, checked: false, radioGroup: 0),
        ]
        try client.setAppMenu(items)
        try client.setWindowMenu(surfaceId: 1, items: items)
        try client.updateItem(MenuItemPatch(itemId: 10, label: "Save*", enabled: false, checked: nil))
        XCTAssertEqual(provider.appMenu[1].label, "Save*")
        XCTAssertFalse(provider.appMenu[1].enabled)

        try client.showContextMenu(ContextMenuRequest(requestId: 7, surfaceId: 1, x: 120, y: 48, items: [items[1]]))
        XCTAssertEqual(provider.lastContext?.requestId, 7)

        try client.setTrayIcon(TrayIconSpec(
            trayId: 1, title: "NV", tooltip: "NativeView", accessibleLabel: "NativeView",
            iconFrames: [], isTemplate: true, visible: true, menuOnLeftClick: false, menuItems: []
        ))
        try client.updateTrayIcon(TrayIconPatch(trayId: 1, title: "NV (2)", tooltip: nil, visible: nil))
        XCTAssertEqual(provider.trays[1]?.title, "NV (2)")
        let rect = try client.getTrayAnchorRect(1)
        XCTAssertEqual(rect?.barEdge, .top)
        try client.removeTrayIcon(1)
        XCTAssertNil(try client.getTrayAnchorRect(1))
    }

    func testWireTransportEventsFanOutCancelAndMalformed() async throws {
        let tx = WireDesktopMenuTransport()
        let client = DesktopMenuClient(transport: tx)

        try client.setTrayIcon(TrayIconSpec(
            trayId: 2, title: "Status", tooltip: "", accessibleLabel: "Status",
            iconFrames: [], isTemplate: true, visible: true, menuOnLeftClick: false, menuItems: []
        ))
        let anchor = try client.getTrayAnchorRect(2)
        XCTAssertNotNil(anchor)

        let taskA = Task<[UInt32], Error> {
            var out: [UInt32] = []
            for try await ev in client.menuAction {
                out.append(ev.itemId)
                if out.count == 2 { break }
            }
            return out
        }
        let taskB = Task<[UInt32], Error> {
            var out: [UInt32] = []
            for try await ev in client.menuAction {
                out.append(ev.itemId)
                if out.count == 1 { break }
            }
            return out
        }
        let taskClosed = Task<UInt64?, Error> {
            for try await ev in client.contextMenuClosed { return ev.requestId }
            return nil
        }
        let taskAvail = Task<Bool?, Error> {
            for try await ev in client.trayAvailabilityChanged { return ev.available }
            return nil
        }

        for _ in 0..<50 where tx.subscriberCount < 4 {
            try await Task.sleep(nanoseconds: 2_000_000)
        }
        XCTAssertEqual(tx.subscriberCount, 4)

        // Malformed payload is ignored without closing streams.
        tx.emit(eventId: DesktopMenuDirectConstants.eventMenuAction, payload: [0xFF])

        var w1 = WireWriter()
        w1.putU8(MenuEventSource.appMenuBar.rawValue)
        w1.putU32(1)
        w1.putU32(10)
        tx.emit(eventId: DesktopMenuDirectConstants.eventMenuAction, payload: w1.bytes)

        var w2 = WireWriter()
        w2.putU64(7)
        tx.emit(eventId: DesktopMenuDirectConstants.eventContextMenuClosed, payload: w2.bytes)

        var w3 = WireWriter()
        w3.putBool(true)
        tx.emit(eventId: DesktopMenuDirectConstants.eventTrayAvailabilityChanged, payload: w3.bytes)

        let seenB = try await taskB.value
        XCTAssertEqual(seenB, [10])

        var w4 = WireWriter()
        w4.putU8(MenuEventSource.trayMenu.rawValue)
        w4.putU32(0)
        w4.putU32(11)
        tx.emit(eventId: DesktopMenuDirectConstants.eventMenuAction, payload: w4.bytes)

        let seenA = try await taskA.value
        let closedId = try await taskClosed.value
        let avail = try await taskAvail.value
        XCTAssertEqual(seenA, [10, 11])
        XCTAssertEqual(closedId, 7)
        XCTAssertEqual(avail, true)
        tx.finishAll()
    }

    func testLiveRuntimeRouterTransport() async throws {
        guard let rt = NvRuntimeLibrary.openFromEnv() else {
            throw XCTSkip("NV_RUNTIME_LIB unset")
        }
        guard let handle = rt.createSession() else {
            XCTFail("failed to create runtime session")
            return
        }
        defer { rt.destroySession(handle) }
        let provider = MemoryDesktopMenuProvider()
        let reg = DesktopMenuHostRegistration(provider)
        _ = reg.register(
            with: rt.api.pointee.register_host_ops!,
            unregister: rt.api.pointee.unregister_host_ops
        )
        defer { reg.unregister() }

        final class ReplyBox {
            var status: Int32 = ModStatus.internalError.rawValue
            var bytes: [UInt8] = []
        }
        var hcb = NvHostCallbacks()
        hcb.host_ctx = UnsafeMutableRawPointer(mutating: reg.opsPointer)
        hcb.invoke = { ctx, serviceId, methodId, requestId, req, outBuf, outCap, outLen in
            guard serviceId == DesktopMenuDirectConstants.serviceId else { return NV_HOST_UNSUPPORTED.rawValue }
            let reply = ReplyBox()
            let done: NvAsyncBytesDone = { doneCtx, _, st, ptr, len in
                guard let doneCtx else { return }
                let box = Unmanaged<ReplyBox>.fromOpaque(doneCtx).takeUnretainedValue()
                box.status = st
                if let ptr, len > 0 { box.bytes = Array(UnsafeBufferPointer(start: ptr, count: len)) }
            }
            let st = DesktopMenuHostRegistration.wireToDirect(
                ctx, NvSurfaceToken(surface_id: 0, reload_gen: 0), requestId, methodId,
                req.ptr, req.len, done, Unmanaged.passUnretained(reply).toOpaque()
            )
            if st < 0 { return st }
            if reply.status < 0 { return reply.status }
            outLen?.pointee = reply.bytes.count
            if reply.bytes.count > outCap { return NV_HOST_BUFFER_TOO_SMALL.rawValue }
            if !reply.bytes.isEmpty, let outBuf {
                reply.bytes.withUnsafeBytes { _ = memcpy(outBuf, $0.baseAddress!, reply.bytes.count) }
            }
            return NV_HOST_OK.rawValue
        }
        XCTAssertEqual(rt.api.pointee.set_host_callbacks(handle, &hcb), 0)
        defer { _ = rt.api.pointee.set_host_callbacks(handle, nil) }

        let router = NvRuntimeRouterTransport(api: rt.api, handle: handle)
        defer { router.shutdown() }
        let client = DesktopMenuClient(transport: router)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.hasAppMenuBar)

        let sink = NvDirectEventSink(sink_ctx: nil, emit_fn: rt.api.pointee.direct_event_emit)
        let actionTask = Task<UInt32?, Error> {
            for try await ev in client.menuAction { return ev.itemId }
            return nil
        }
        try await Task.sleep(nanoseconds: 10_000_000)
        _ = DesktopMenuHostRegistration.emitMenuAction(
            sink: sink,
            target: NvSurfaceToken(surface_id: 0, reload_gen: 0),
            source: .appMenuBar,
            surfaceId: 1,
            itemId: 42
        )
        let got = try await actionTask.value
        XCTAssertEqual(got, 42)
    }
}
