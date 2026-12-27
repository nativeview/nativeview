import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSyncDirect
import XCTest

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot() -> URL? {
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        if FileManager.default.fileExists(atPath: dir.appendingPathComponent("Cargo.lock").path) {
            return dir
        }
        dir.deleteLastPathComponent()
    }
    return nil
}

private func runScopedRoom(_ client: SyncClient) throws {
    let scoped = try client.createRoom(roomName: "scoped-room")
    XCTAssertEqual(try client.liveRoomCount(), 1)
    _ = scoped
}

final class SyncClientTests: XCTestCase {
    func testLiveRuntimeSyncClient() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_SYNC_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? env["NV_SYNC_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_sync.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build sync` to run live libnv_runtime SyncClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed")
            return
        }
        let syncMod = try SyncModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing")
            return
        }
        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create failed")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            syncMod.unregister()
        }
        let client = SyncClient(transport: router)

        // 1. Subscribe to push events (fan-out + early unsubscribe).
        let sub1Events = NvLockedState<[SyncDocChangedEvent]>([])
        let sub2Events = NvLockedState<[SyncDocChangedEvent]>([])
        let t1 = Task {
            for try await ev in client.docChanged {
                let n = sub1Events.withLock { arr -> Int in
                    arr.append(ev)
                    return arr.count
                }
                if n >= 2 { break }
            }
        }
        let t2 = Task {
            for try await ev in client.docChanged {
                sub2Events.withLock { $0.append(ev) }
                break
            }
        }
        try await Task.sleep(nanoseconds: 20_000_000)

        let alice = try client.createRoom(roomName: "design-review")
        let bob = try client.createRoom(roomName: "design-review")
        XCTAssertEqual(try client.liveRoomCount(), 2)
        XCTAssertEqual(try client.status(alice), .offline)

        // 2. EXT-5 SyncValue tagged enum: all 7 variants round-trip.
        let variants: [(String, SyncValue)] = [
            ("v.null", .null),
            ("v.bool", .bool(true)),
            ("v.u32", .uint32(42)),
            ("v.u64", .uint64(9_000_000_000)),
            ("v.i64", .int64(-12345)),
            ("v.text", .text("Launch Plan")),
            ("v.bytes", .bytes([0xde, 0xad, 0xbe, 0xef])),
        ]
        for (i, (k, v)) in variants.enumerated() {
            let op = try client.setLww(room: alice, key: k, value: v, nowMs: 1_000 + UInt64(i))
            XCTAssertEqual(op.peerId, try client.peerId(alice))
            XCTAssertEqual(try client.getLww(room: alice, key: k), v)
        }
        try await t1.value
        try await t2.value
        XCTAssertEqual(sub1Events.withLock { $0.count }, 2)
        XCTAssertEqual(sub2Events.withLock { $0.count }, 1)

        // 3. RGA list + PN-Counter + snapshot convergence.
        let i1 = try client.listPush(room: alice, key: "tasks", value: .text("Ship SDK"))
        _ = try client.listPush(room: alice, key: "tasks", value: .text("Write docs"))
        _ = try client.listDelete(room: alice, key: "tasks", target: i1)
        let items = try client.listRead(room: alice, key: "tasks")
        XCTAssertEqual(items.count, 1)
        XCTAssertEqual(items[0].value, .text("Write docs"))

        _ = try client.counterIncrement(room: alice, key: "likes", delta: 10)
        _ = try client.counterDecrement(room: alice, key: "likes", delta: 3)
        XCTAssertEqual(try client.counterValue(room: alice, key: "likes"), 7)

        let snap = try client.exportSnapshot(alice)
        try client.ingestSyncFrame(room: bob, bytes: snap, nowMs: 2_000)
        XCTAssertEqual(try client.getLww(room: bob, key: "v.text"), .text("Launch Plan"))
        XCTAssertEqual(try client.counterValue(room: bob, key: "likes"), 7)

        // 3b. Collaborative text: edits, marks, range diffs, anchors, undo/redo, convergence.
        let rev1 = try client.textEdit(
            room: alice,
            key: "notes.body",
            ops: [.insert(at: 0, text: "hello world")],
            join: false,
            nowMs: 2_100
        )
        XCTAssertEqual(try client.textRead(room: alice, key: "notes.body"), "hello world")
        let anchor = try client.textAnchor(room: alice, key: "notes.body", offset: 6, bias: .after)
        _ = try client.textEdit(
            room: alice,
            key: "notes.body",
            ops: [
                .insert(at: 0, text: "say "),
                .mark(start: 4, end: 9, kind: 1, expand: .after, value: .bool(true)),
            ],
            join: false,
            nowMs: 2_110
        )
        XCTAssertEqual(try client.textRead(room: alice, key: "notes.body"), "say hello world")
        let resolved = try XCTUnwrap(
            try client.textResolveAnchor(room: alice, key: "notes.body", anchor: anchor)
        )
        XCTAssertEqual(resolved.offset, 10)
        XCTAssertFalse(resolved.gone)
        let marks = try client.textMarks(room: alice, key: "notes.body", start: 0, end: 15)
        XCTAssertEqual(marks.count, 1)
        XCTAssertEqual(marks[0].expand, .after)
        let tdelta = try client.textChangesSince(
            room: alice,
            key: "notes.body",
            sinceRevision: rev1
        )
        XCTAssertGreaterThanOrEqual(tdelta.changes.count, 2)
        XCTAssertTrue(try client.textCanUndo(alice))
        XCTAssertTrue(try client.textUndo(room: alice, nowMs: 2_120))
        XCTAssertEqual(try client.textRead(room: alice, key: "notes.body"), "hello world")
        XCTAssertTrue(try client.textCanRedo(alice))
        XCTAssertTrue(try client.textRedo(room: alice, nowMs: 2_130))
        XCTAssertEqual(try client.textRead(room: alice, key: "notes.body"), "say hello world")
        try client.ingestSyncFrame(room: bob, bytes: try client.exportSnapshot(alice), nowMs: 2_140)
        XCTAssertEqual(try client.textRead(room: bob, key: "notes.body"), "say hello world")

        // 4. Presence push event + burst stress.
        let presenceEvs = NvLockedState<[SyncPresenceChangedEvent]>([])
        let pt = Task {
            for try await ev in client.presenceChanged {
                presenceEvs.withLock { $0.append(ev) }
                break
            }
        }
        let outEvs = NvLockedState<Int>(0)
        let ot = Task {
            for try await ev in client.outboundReady where ev.isPresence {
                let c = outEvs.withLock { n -> Int in
                    n += 1
                    return n
                }
                if c >= 25 { break }
            }
        }
        try await Task.sleep(nanoseconds: 20_000_000)

        let meta = Array("alice".utf8)
        try client.setPresenceMeta(room: alice, meta: meta)
        for k in 0..<25 {
            try client.setCursor(room: alice, x: Float(10 + k), y: Float(20 + k))
        }
        try await ot.value
        XCTAssertEqual(outEvs.withLock { $0 }, 25)

        let pframe = try XCTUnwrap(try client.pollPresenceFrame(room: alice, nowMs: 3_000))
        XCTAssertEqual(try client.ingestPresenceFrame(room: bob, bytes: pframe, nowMs: 3_010), 1)
        try await pt.value
        XCTAssertEqual(presenceEvs.withLock { $0.first?.peers.first?.meta }, meta)

        // A refused join is reported. Header and refusal keep their layout in every version: the
        // header of the join with operation 7, no operation id, one id, reason, reserved, detail.
        try client.connect(alice)
        XCTAssertEqual(try client.status(alice), .connecting)
        let join = [UInt8](try XCTUnwrap(client.popSyncOutbound(alice)))
        var refusal = Array(join.prefix(12)) + [UInt8](repeating: 0, count: 26)
        refusal[1] = 7
        refusal[28] = 1
        refusal[32] = 8
        try client.ingestSyncFrame(room: alice, bytes: Data(refusal), nowMs: 3_020)
        XCTAssertEqual(try client.status(alice), .refused)
        XCTAssertEqual(try client.refusal(alice)?.reason, .unsupportedVersion)
        XCTAssertEqual(try client.access(alice), .readWrite)

        // The room says that peer 2 is "Ann", with id "a": operation 8, then the update.
        XCTAssertNil(try client.person(room: alice, peerId: 2))
        let update: [UInt8] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0,
            97, 3, 0, 0, 0, 65, 110, 110, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ]
        var people = Array(join.prefix(12)) + update
        people[1] = 8
        try client.ingestSyncFrame(room: alice, bytes: Data(people), nowMs: 3_030)
        let ann = try XCTUnwrap(client.person(room: alice, peerId: 2))
        XCTAssertEqual([ann.id, ann.name], ["a", "Ann"])
        XCTAssertNil(ann.image)

        // 5. EXT-4 explicit close, double-close, use-after-close, ARC deinit auto-close.
        try alice.close()
        try bob.close()
        XCTAssertEqual(try client.liveRoomCount(), 0)
        XCTAssertThrowsError(try alice.close())
        XCTAssertThrowsError(try client.status(alice))

        try runScopedRoom(client)
        XCTAssertEqual(try client.liveRoomCount(), 0)

        // 6. Malformed wire rejected.
        var bad = WireReader([0xFF])
        XCTAssertThrowsError(try SyncValue.decodeWire(from: &bad))
    }
}
