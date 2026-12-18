import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewHttpDirect
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
private typealias NvRegisterHttpServiceFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafeMutableRawPointer,
    UInt8
) -> UnsafeMutableRawPointer?
private typealias NvUnregisterHttpServiceFn = @convention(c) (
    UnsafeMutableRawPointer,
    UnsafeMutableRawPointer?
) -> Void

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

/// Minimal POSIX loopback HTTP/1.1 test server bound to `127.0.0.1:0`.
private final class LocalLoopbackHttpServer: @unchecked Sendable {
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
        let parts = firstLine.split(separator: " ")
        let method = parts.count > 0 ? String(parts[0]) : "GET"
        let path = parts.count > 1 ? String(parts[1]) : "/"

        let statusLine: String
        let body: String
        if path == "/hello" {
            statusLine = "HTTP/1.1 200 OK"
            body = "hello-from-swift-http-server"
        } else if path == "/echo" && method == "POST" {
            let splitRange = raw.range(of: "\r\n\r\n")
            let reqBody = splitRange.map { String(raw[$0.upperBound...]) } ?? ""
            statusLine = "HTTP/1.1 200 OK"
            body = "echo:\(reqBody)"
        } else {
            statusLine = "HTTP/1.1 404 Not Found"
            body = "missing"
        }
        let bodyBytes = Array(body.utf8)
        let response =
            "\(statusLine)\r\n" +
            "Content-Type: text/plain; charset=utf-8\r\n" +
            "X-Test-Server: swift-loopback\r\n" +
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

final class HttpClientTests: XCTestCase {
    func testHttpClientOverLiveLibNvRuntimeAndRustDirectHttpEngine() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let httpLibPath = env["NV_HTTP_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("packages/modules/http/cxx/ffi/target/debug/libnv_http_ffi.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let httpLibPath, FileManager.default.fileExists(atPath: httpLibPath)
        else {
            throw XCTSkip("Build nativeview-runtime-cdylib and http/cxx/ffi to run live libnv_runtime HttpClient test")
        }

        let server = try LocalLoopbackHttpServer()
        defer { server.stop() }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_LOCAL),
              let httpLib = dlopen(httpLibPath, RTLD_NOW | RTLD_LOCAL)
        else {
            XCTFail("dlopen failed")
            return
        }
        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface"),
              let regOpsSym = dlsym(rtLib, "nv_runtime_register_host_ops"),
              let unregOpsSym = dlsym(rtLib, "nv_runtime_unregister_host_ops"),
              let regBridgeSym = dlsym(rtLib, "nv_runtime_register_wire_bridge"),
              let regHttpSym = dlsym(httpLib, "nv_http_runtime_service_register"),
              let unregHttpSym = dlsym(httpLib, "nv_http_runtime_service_unregister")
        else {
            XCTFail("Required runtime/http symbols missing")
            return
        }

        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        let regHttp = unsafeBitCast(regHttpSym, to: NvRegisterHttpServiceFn.self)
        let unregHttp = unsafeBitCast(unregHttpSym, to: NvUnregisterHttpServiceFn.self)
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
            XCTFail("nv_runtime create returned nil")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let svcHandle = regHttp(regOpsSym, regBridgeSym, 1)
        XCTAssertNotNil(svcHandle)
        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            unregHttp(unregOpsSym, svcHandle)
        }

        let client = HttpClient(transport: router)

        // 1. Live GET against local loopback server
        let getResp = try await client.send(req: HttpRequest(
            method: .get,
            url: "http://127.0.0.1:\(server.port)/hello",
            headers: [HttpHeader(name: "X-Caller", value: "swift")],
            body: [],
            timeoutMs: 5_000,
            maxResponseBytes: 65_536,
            followRedirects: true
        ))
        XCTAssertEqual(getResp.status, 200)
        XCTAssertEqual(String(decoding: getResp.body, as: UTF8.self), "hello-from-swift-http-server")
        XCTAssertTrue(getResp.headers.contains(where: { $0.name.lowercased() == "x-test-server" && $0.value == "swift-loopback" }))

        // 2. Live POST echoing request body
        let postResp = try await client.send(req: HttpRequest(
            method: .post,
            url: "http://127.0.0.1:\(server.port)/echo",
            headers: [HttpHeader(name: "Content-Type", value: "text/plain")],
            body: Array("swift-payload".utf8),
            timeoutMs: 5_000,
            maxResponseBytes: 65_536,
            followRedirects: false
        ))
        XCTAssertEqual(postResp.status, 200)
        XCTAssertEqual(String(decoding: postResp.body, as: UTF8.self), "echo:swift-payload")

        // 3. 404 response
        let notFound = try await client.send(req: HttpRequest(
            method: .get,
            url: "http://127.0.0.1:\(server.port)/nope",
            headers: [],
            body: [],
            timeoutMs: 5_000,
            maxResponseBytes: 65_536,
            followRedirects: false
        ))
        XCTAssertEqual(notFound.status, 404)

        // 4. SSRF / invalid scheme error from Rust DirectHttpEngine propagates cleanly
        do {
            _ = try await client.send(req: HttpRequest(
                method: .get,
                url: "file:///etc/passwd",
                headers: [],
                body: [],
                timeoutMs: 5_000,
                maxResponseBytes: 65_536,
                followRedirects: false
            ))
            XCTFail("Expected non-HTTP scheme to fail")
        } catch DirectError.status(let code) {
            XCTAssertLessThan(code, 0)
        }
    }
}
