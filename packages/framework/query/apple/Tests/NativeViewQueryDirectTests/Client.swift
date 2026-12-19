import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewQueryDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot(from file: String = #filePath) -> URL? {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

private final class LocalLoopbackRpcServer: @unchecked Sendable {
    private let listenFd: Int32
    let port: UInt16
    private let stopped = NvLockedState(false)
    private let thread: Thread

    init() throws {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw DirectError.status(ModStatus.ioError.rawValue) }
        var one: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bindRc = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bindRc == 0, listen(fd, 16) == 0 else {
            close(fd)
            throw DirectError.status(ModStatus.ioError.rawValue)
        }
        var bound = sockaddr_in()
        var boundLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &bound) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                getsockname(fd, $0, &boundLen)
            }
        }
        self.listenFd = fd
        self.port = UInt16(bigEndian: bound.sin_port)

        let stopBox = self.stopped
        let t = Thread {
            while !stopBox.withLock({ $0 }) {
                var clientAddr = sockaddr_in()
                var clientLen = socklen_t(MemoryLayout<sockaddr_in>.size)
                let clientFd = withUnsafeMutablePointer(to: &clientAddr) {
                    $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                        accept(fd, $0, &clientLen)
                    }
                }
                if clientFd < 0 { break }
                Self.handleClient(clientFd)
                close(clientFd)
            }
        }
        self.thread = t
        t.start()
    }

    func stop() {
        stopped.withLock { $0 = true }
        shutdown(listenFd, SHUT_RDWR)
        close(listenFd)
    }

    private static func handleClient(_ fd: Int32) {
        var reqBuf = [UInt8](repeating: 0, count: 8192)
        let n = read(fd, &reqBuf, reqBuf.count)
        guard n > 0 else { return }
        let raw = String(decoding: reqBuf[0..<n], as: UTF8.self)
        let firstLine = raw.split(separator: "\r\n", maxSplits: 1).first ?? ""

        let extraHeaders: String
        let body: String
        if firstLine.contains("UpdateUser") {
            extraHeaders = "Nv-Invalidate: users\r\n"
            body = "updated-swift"
        } else {
            extraHeaders = ""
            body = "user:alice-swift"
        }
        let bodyBytes = Array(body.utf8)
        let response =
            "HTTP/1.1 200 OK\r\n" +
            "Content-Type: application/cbor\r\n" +
            extraHeaders +
            "Content-Length: \(bodyBytes.count)\r\n" +
            "Connection: close\r\n\r\n" +
            body
        let outBytes = Array(response.utf8)
        outBytes.withUnsafeBufferPointer { ptr in
            var sent = 0
            while sent < ptr.count {
                let w = write(fd, ptr.baseAddress!.advanced(by: sent), ptr.count - sent)
                if w <= 0 { break }
                sent += w
            }
        }
    }
}

final class QueryClientLiveTests: XCTestCase {
    func testLiveRuntimeQueryClient() async throws {
        guard let repoRoot = findRepoRoot() else {
            throw XCTSkip("Could not locate repo root")
        }
        let rtPath = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"]
            ?? repoRoot.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modPath = ProcessInfo.processInfo.environment["NV_QUERY_DYLIB"]
            ?? repoRoot.appendingPathComponent("target/debug/libnativeview_query.dylib").path
        guard FileManager.default.fileExists(atPath: rtPath),
              FileManager.default.fileExists(atPath: modPath) else {
            throw XCTSkip("Build libnv_runtime and libnativeview_query first")
        }

        let server = try LocalLoopbackRpcServer()
        defer { server.stop() }

        guard let rtHandle = dlopen(rtPath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(libnv_runtime) failed")
            return
        }
        guard let sym = dlsym(rtHandle, "nv_runtime_get_interface") else {
            XCTFail("dlsym(nv_runtime_get_interface) failed")
            return
        }
        let getApi = unsafeBitCast(sym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let queryMod = try QueryModule.load(path: modPath)
        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create returned nil")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            queryMod.unregister()
        }

        let query = QueryClient(transport: router)
        let ev1 = NvLockedState<[QuerySlotsChangedEvent]>([])
        let ev2 = NvLockedState<[QuerySlotsChangedEvent]>([])

        let t1 = Task {
            do {
                for try await ev in query.slotsChanged {
                    ev1.withLock { $0.append(ev) }
                }
            } catch {}
        }
        let t2 = Task {
            do {
                for try await ev in query.slotsChanged {
                    ev2.withLock { $0.append(ev) }
                }
            } catch {}
        }
        try await Task.sleep(nanoseconds: 20_000_000)

        let qcfg = QueryClientConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            rpcPrefix: "/rpc",
            defaultStaleTimeMs: 60_000,
            defaultGcTimeMs: 300_000,
            bearerToken: "swift-tok",
            allowLoopback: true,
            timeoutMs: 5_000
        )
        let h = try query.createClient(qcfg)
        XCTAssertEqual(try query.liveClientCount(), 1)

        let opts = QueryOptions(
            staleTimeMs: 60_000,
            gcTimeMs: 300_000,
            retryCount: 0,
            refetchOnFocus: true,
            refetchOnReconnect: true
        )
        let slot = try query.subscribe(
            client: h,
            procName: "app.v1.Users/Get",
            argBytes: Array("id=1".utf8),
            tags: ["users"],
            opts: opts
        )
        XCTAssertEqual(try query.read(client: h, slotHandle: slot).state, .pending)

        // 1. Live async fetch
        let fetched = try await query.fetch(client: h, slotHandle: slot)
        XCTAssertEqual(fetched.state, .fresh)
        XCTAssertEqual(String(decoding: fetched.dataBytes ?? [], as: UTF8.self), "user:alice-swift")
        XCTAssertFalse(try query.isStale(client: h, slotHandle: slot))

        // 2. Live async runAction invalidating `users` tag
        let actionOut = try await query.runAction(
            client: h,
            procName: "app.v1.Users/UpdateUser",
            argBytes: Array("patch".utf8)
        )
        XCTAssertEqual(String(decoding: actionOut, as: UTF8.self), "updated-swift")
        XCTAssertTrue(try query.isStale(client: h, slotHandle: slot))
        XCTAssertTrue(try query.onFocus(h).contains(slot))
        XCTAssertTrue(try query.onReconnect(h).contains(slot))

        // 3. NV0Q v2 dehydrate/hydrate
        let nv0q = try query.dehydrate(h)
        XCTAssertEqual(Array(nv0q.prefix(4)), Array("NV0Q".utf8))
        let h2 = try query.createClient(qcfg)
        XCTAssertEqual(try query.hydrate(client: h2, nv0qBytes: nv0q), 1)
        let slot2 = try query.subscribe(
            client: h2,
            procName: "app.v1.Users/Get",
            argBytes: Array("id=1".utf8),
            tags: [],
            opts: opts
        )
        XCTAssertEqual(
            String(decoding: try query.read(client: h2, slotHandle: slot2).dataBytes ?? [], as: UTF8.self),
            "user:alice-swift"
        )

        // 4. Fan-out, unsubscribe, and 100-update stress burst
        try await Task.sleep(nanoseconds: 20_000_000)
        let c1Before = ev1.withLock { $0.count }
        let c2Before = ev2.withLock { $0.count }
        XCTAssertGreaterThan(c1Before, 0)
        XCTAssertGreaterThan(c2Before, 0)
        t2.cancel()
        try await Task.sleep(nanoseconds: 10_000_000)
        let c2AfterCancel = ev2.withLock { $0.count }

        for i in 0..<100 {
            try query.setQueryData(
                client: h,
                procName: "app.v1.Users/Get",
                argBytes: Array("id=1".utf8),
                dataBytes: Array("v-\(i)".utf8)
            )
        }
        try await Task.sleep(nanoseconds: 30_000_000)
        XCTAssertGreaterThanOrEqual(ev1.withLock { $0.count }, c1Before + 100)
        XCTAssertEqual(ev2.withLock { $0.count }, c2AfterCancel)
        t1.cancel()

        // 5. Handle close
        try query.destroyClient(h2)
        try query.destroyClient(h)
        XCTAssertEqual(try query.liveClientCount(), 0)
    }
}
