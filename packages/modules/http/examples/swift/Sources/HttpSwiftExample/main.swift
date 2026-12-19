import Darwin
import Foundation
import NativeViewHost
import NativeViewHttpDirect

private final class LoopbackTestServer: @unchecked Sendable {
    private let listenFd: Int32
    let port: UInt16

    init() throws {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        precondition(fd >= 0)
        var one: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, socklen_t(MemoryLayout<Int32>.size))
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        addr.sin_port = 0
        let rc = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        precondition(rc == 0 && listen(fd, 4) == 0)
        var bound = sockaddr_in()
        var len = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &bound) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &len) }
        }
        self.listenFd = fd
        self.port = UInt16(bigEndian: bound.sin_port)
        DispatchQueue.global(qos: .userInitiated).async {
            let client = accept(fd, nil, nil)
            guard client >= 0 else { return }
            defer { close(client) }
            var buf = [UInt8](repeating: 0, count: 2048)
            _ = recv(client, &buf, buf.count, 0)
            let body = "hello-from-swift-example-server"
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
            _ = resp.withCString { send(client, $0, strlen($0), 0) }
        }
    }

    deinit { close(listenFd) }
}

/// Wire `NvServiceTransport` backed by `URLSession` for standalone execution.
/// In a NativeView host surface, pass `NvRuntimeRouterTransport(api:handle:)` to call the Rust HTTP engine.
private final class UrlSessionHttpTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        var r = WireReader(request)
        let req = try HttpRequest.decodeWire(from: &r)
        try r.requireEnd()
        guard let url = URL(string: req.url) else { throw DirectError.status(ModStatus.invalidArg.rawValue) }
        var urlReq = URLRequest(url: url)
        urlReq.httpMethod = "GET"
        for h in req.headers { urlReq.addValue(h.value, forHTTPHeaderField: h.name) }
        let (data, rawResp) = try await URLSession.shared.data(for: urlReq)
        let httpResp = rawResp as! HTTPURLResponse
        let out = HttpResponse(
            status: UInt16(httpResp.statusCode),
            headers: httpResp.allHeaderFields.map { HttpHeader(name: "\($0.key)", value: "\($0.value)") },
            body: Array(data),
            finalUrl: httpResp.url?.absoluteString ?? req.url
        )
        var w = WireWriter()
        try out.encodeWire(into: &w)
        return w.bytes
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> { AsyncStream { $0.finish() } }
}

@main
struct HttpSwiftExample {
    static func main() async throws {
        let server = try LoopbackTestServer()
        let url = "http://127.0.0.1:\(server.port)/hello"
        NvServiceRegistry.shared.setDefaultTransport(UrlSessionHttpTransport())

        // #region quickstart
        let http = HttpClient()
        let response = try await http.send(HttpRequest(
            method: .get,
            url: url,
            headers: [HttpHeader(name: "X-Client", value: "nativeview-swift")],
            body: [],
            timeoutMs: 5_000,
            maxResponseBytes: 65_536,
            followRedirects: true
        ))
        let body = String(decoding: response.body, as: UTF8.self)
        // #endregion quickstart

        precondition(response.status == 200 && body == "hello-from-swift-example-server")
        print("Swift HttpClient example passed (\(response.status)): \(body)")
    }
}
