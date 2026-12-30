import CryptoKit
import Darwin
import Foundation
import NativeViewHost

/// Multi-connection POSIX loopback HTTP/1.1 test server bound to `127.0.0.1:0`.
///
/// Supports keep-alive connection reuse, chunked request body decoding, streaming slow responses,
/// `Range` / `If-Range` / `ETag` `206 Partial Content` resumable downloads, cacheable responses
/// with hit counters, cookie echo, redirects, `401 Basic` auth, and beacon tracking.
final class TestLoopbackServer: @unchecked Sendable {
    private struct State {
        var stopped = false
        var cacheHits = 0
        var rangeRequests = 0
        var beaconPayloads: [Data] = []
        var lastRedirectAuthHeader: String? = nil
        var requests: [Request] = []
        var isReleased = false
    }

    struct Request: Sendable {
        let method: String
        let path: String
        let headers: [String: String]
        let bodyLength: Int
    }

    private let listenFd: Int32
    let port: UInt16
    let downloadableData: [UInt8]
    let downloadableSha256: [UInt8]
    private let state = NvLockedState(State())
    private let acceptThread: Thread

    var baseURL: String { "http://127.0.0.1:\(port)" }
    var cacheHitCount: Int { state.withLock { $0.cacheHits } }
    var rangeRequestCount: Int { state.withLock { $0.rangeRequests } }
    var receivedBeacons: [Data] { state.withLock { $0.beaconPayloads } }
    var lastRedirectAuthHeader: String? { state.withLock { $0.lastRedirectAuthHeader } }

    /// Lets `/download-held` send its second half.
    func release() { state.withLock { $0.isReleased = true } }

    func requests(to path: String) -> [Request] {
        state.withLock { $0.requests.filter { $0.path == path } }
    }

    init(downloadSize: Int = 256 * 1024) throws {
        var payload = [UInt8](repeating: 0, count: downloadSize)
        for i in 0..<downloadSize {
            payload[i] = UInt8((i &* 31 &+ 17) & 0xFF)
        }
        self.downloadableData = payload
        self.downloadableSha256 = Array(SHA256.hash(data: payload))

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
        guard bindRc == 0, listen(fd, 64) == 0 else {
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

        let t = Thread()
        self.acceptThread = t
        let serverBox = UncheckedBox(self)
        DispatchQueue.global(qos: .userInitiated).async {
            serverBox.value.acceptLoop()
        }
    }

    func stop() {
        state.withLock { $0.stopped = true }
        shutdown(listenFd, SHUT_RDWR)
        close(listenFd)
    }

    private func acceptLoop() {
        while !state.withLock({ $0.stopped }) {
            var clientAddr = sockaddr_in()
            var clientLen = socklen_t(MemoryLayout<sockaddr_in>.size)
            let clientFd = withUnsafeMutablePointer(to: &clientAddr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    accept(listenFd, $0, &clientLen)
                }
            }
            if clientFd < 0 { break }
            var noSigPipe: Int32 = 1
            setsockopt(clientFd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
            let box = UncheckedBox(self)
            DispatchQueue.global(qos: .userInitiated).async {
                box.value.handleConnection(clientFd)
                close(clientFd)
            }
        }
    }

    private struct ParsedRequest {
        let method: String
        let path: String
        let headers: [String: String]
        let body: [UInt8]
    }

    private func handleConnection(_ fd: Int32) {
        var leftover: [UInt8] = []
        while !state.withLock({ $0.stopped }) {
            guard let req = readRequest(fd: fd, leftover: &leftover) else {
                return
            }
            let keepAlive = req.headers["connection"]?.lowercased() != "close"
            let shouldContinue = respond(fd: fd, req: req, keepAlive: keepAlive)
            if !shouldContinue || !keepAlive {
                return
            }
        }
    }

    private func readRequest(fd: Int32, leftover: inout [UInt8]) -> ParsedRequest? {
        var buf = leftover
        leftover = []
        var tmp = [UInt8](repeating: 0, count: 16 * 1024)
        var headerEnd: Int? = findHeaderEnd(in: buf)
        while headerEnd == nil {
            let n = read(fd, &tmp, tmp.count)
            if n <= 0 { return nil }
            buf.append(contentsOf: tmp[0..<n])
            headerEnd = findHeaderEnd(in: buf)
        }
        guard let hEnd = headerEnd else { return nil }
        let headerBytes = buf[0..<hEnd]
        var bodyBytes = Array(buf[(hEnd + 4)...])

        let headerStr = String(decoding: headerBytes, as: UTF8.self)
        let lines = headerStr.components(separatedBy: "\r\n")
        guard let first = lines.first else { return nil }
        let parts = first.split(separator: " ")
        let method = parts.count > 0 ? String(parts[0]) : "GET"
        let path = parts.count > 1 ? String(parts[1]) : "/"

        var headers: [String: String] = [:]
        for line in lines.dropFirst() {
            if let colon = line.firstIndex(of: ":") {
                let k = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
                let v = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                headers[k] = v
            }
        }

        if let te = headers["transfer-encoding"]?.lowercased(), te.contains("chunked") {
            let decoded = readChunkedBody(fd: fd, initial: bodyBytes)
            return ParsedRequest(method: method, path: path, headers: headers, body: decoded)
        }

        if let clStr = headers["content-length"], let cl = Int(clStr), cl > 0 {
            while bodyBytes.count < cl {
                let n = read(fd, &tmp, tmp.count)
                if n <= 0 { break }
                bodyBytes.append(contentsOf: tmp[0..<n])
            }
            if bodyBytes.count > cl {
                leftover = Array(bodyBytes[cl...])
                bodyBytes = Array(bodyBytes[0..<cl])
            }
        } else if !bodyBytes.isEmpty {
            leftover = bodyBytes
            bodyBytes = []
        }

        return ParsedRequest(method: method, path: path, headers: headers, body: bodyBytes)
    }

    private func readChunkedBody(fd: Int32, initial: [UInt8]) -> [UInt8] {
        var buf = initial
        var out: [UInt8] = []
        var tmp = [UInt8](repeating: 0, count: 16 * 1024)
        var cursor = 0

        func ensure(_ needed: Int) -> Bool {
            while buf.count - cursor < needed {
                let n = read(fd, &tmp, tmp.count)
                if n <= 0 { return false }
                buf.append(contentsOf: tmp[0..<n])
            }
            return true
        }

        while true {
            while true {
                if let crlf = findCrlf(in: buf, from: cursor) {
                    let sizeLine = String(decoding: buf[cursor..<crlf], as: UTF8.self)
                        .split(separator: ";").first
                        .map { String($0).trimmingCharacters(in: .whitespaces) } ?? "0"
                    cursor = crlf + 2
                    let chunkLen = Int(sizeLine, radix: 16) ?? 0
                    if chunkLen == 0 {
                        return out
                    }
                    guard ensure(chunkLen + 2) else { return out }
                    out.append(contentsOf: buf[cursor..<(cursor + chunkLen)])
                    cursor += chunkLen + 2
                    break
                }
                let n = read(fd, &tmp, tmp.count)
                if n <= 0 { return out }
                buf.append(contentsOf: tmp[0..<n])
            }
        }
    }

    private func respond(fd: Int32, req: ParsedRequest, keepAlive: Bool) -> Bool {
        let connHeader = keepAlive ? "keep-alive" : "close"
        state.withLock {
            $0.requests.append(Request(method: req.method, path: req.path, headers: req.headers, bodyLength: req.body.count))
        }
        // `/hops/3` redirects to `/hops/2` and so on, `/hops/0` to `/download`.
        if req.path.hasPrefix("/hops/"), let left = Int(req.path.dropFirst(6)) {
            let target = left > 0 ? "/hops/\(left - 1)" : "/download"
            let status = req.method == "GET" ? "302 Found" : "307 Temporary Redirect"
            return sendResponse(fd: fd, status: status, headers: ["Location": target, "Connection": connHeader], body: [])
        }

        // `/redirect/303` answers with that status and leads to `/download`.
        if req.path.hasPrefix("/redirect/"), let status = Int(req.path.dropFirst(10)) {
            let headers = ["Location": "/download", "Connection": connHeader]
            return sendResponse(fd: fd, status: "\(status) Redirect", headers: headers, body: [])
        }

        switch req.path {
        case "/keepalive":
            let body = Array("ok-\(req.method)-\(req.headers["traceparent"] ?? "none")".utf8)
            return sendResponse(
                fd: fd,
                status: "200 OK",
                headers: ["Content-Type": "text/plain", "Connection": connHeader],
                body: body
            )

        case "/echo":
            return sendResponse(
                fd: fd,
                status: "200 OK",
                headers: [
                    "Content-Type": req.headers["content-type"] ?? "application/octet-stream",
                    "X-Body-Sha256": sha256Hex(req.body),
                    "Connection": connHeader,
                ],
                body: req.body
            )

        case "/stream":
            let total = 64 * 1024
            var payload = [UInt8](repeating: 0, count: total)
            for i in 0..<total { payload[i] = UInt8(i & 0xFF) }
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: \(total)\r\nConnection: close\r\n\r\n"
            guard writeAll(fd: fd, bytes: Array(head.utf8)) else { return false }
            var off = 0
            while off < total {
                let end = min(off + 4096, total)
                guard writeAll(fd: fd, bytes: Array(payload[off..<end])) else { return false }
                off = end
                Thread.sleep(forTimeInterval: 0.002)
            }
            return false

        case "/slow-stream":
            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
            guard writeAll(fd: fd, bytes: Array(head.utf8)) else { return false }
            for i in 0..<200 {
                if state.withLock({ $0.stopped }) { break }
                let msg = "tick-\(i)\n"
                let chunk = "\(String(msg.utf8.count, radix: 16))\r\n\(msg)\r\n"
                if !writeAll(fd: fd, bytes: Array(chunk.utf8)) { return false }
                Thread.sleep(forTimeInterval: 0.02)
            }
            _ = writeAll(fd: fd, bytes: Array("0\r\n\r\n".utf8))
            return false

        case "/download-held":
            let half = downloadableData.count / 2
            let head = "HTTP/1.1 200 OK\r\nETag: \"v1\"\r\nContent-Length: \(downloadableData.count)\r\nConnection: close\r\n\r\n"
            guard writeAll(fd: fd, bytes: Array(head.utf8) + downloadableData[..<half]) else { return false }
            while !state.withLock({ $0.isReleased || $0.stopped }) { Thread.sleep(forTimeInterval: 0.005) }
            _ = writeAll(fd: fd, bytes: Array(downloadableData[half...]))
            return false

        case "/download", "/download-throttled":
            let throttled = (req.path == "/download-throttled")
            let total = downloadableData.count
            let etag = "\"nv-dl-v1\""
            var start = 0
            var isPartial = false
            if let range = req.headers["range"], range.hasPrefix("bytes=") {
                let spec = String(range.dropFirst("bytes=".count))
                let parts = spec.split(separator: "-", omittingEmptySubsequences: false)
                if let s = parts.first.flatMap({ Int($0) }), s > 0, s < total {
                    start = s
                    isPartial = true
                    state.withLock { $0.rangeRequests += 1 }
                }
            }
            let slice = Array(downloadableData[start..<total])
            var hdrs: [String: String] = [
                "Content-Type": "application/octet-stream",
                "Accept-Ranges": "bytes",
                "ETag": etag,
                "Connection": "close",
            ]
            let status: String
            if isPartial {
                status = "206 Partial Content"
                hdrs["Content-Range"] = "bytes \(start)-\(total - 1)/\(total)"
            } else {
                status = "200 OK"
            }
            var head = "HTTP/1.1 \(status)\r\n"
            for (k, v) in hdrs { head += "\(k): \(v)\r\n" }
            head += "Content-Length: \(slice.count)\r\n\r\n"
            guard writeAll(fd: fd, bytes: Array(head.utf8)) else { return false }
            if throttled {
                var off = 0
                while off < slice.count {
                    let end = min(off + 8192, slice.count)
                    guard writeAll(fd: fd, bytes: Array(slice[off..<end])) else { return false }
                    off = end
                    Thread.sleep(forTimeInterval: 0.015)
                }
            } else {
                _ = writeAll(fd: fd, bytes: slice)
            }
            return false

        case "/not-gzip":
            return sendResponse(
                fd: fd, status: "200 OK",
                headers: ["Content-Encoding": "gzip", "Connection": "close"], body: Array("this is not gzip".utf8)
            )

        case "/cacheable":
            let hit = state.withLock { s -> Int in
                s.cacheHits += 1
                return s.cacheHits
            }
            return sendResponse(
                fd: fd,
                status: "200 OK",
                headers: [
                    "Content-Type": "text/plain",
                    "Cache-Control": "public, max-age=60",
                    "Connection": connHeader,
                ],
                body: Array("cached-hit-\(hit)".utf8)
            )

        case "/cookies":
            let cookieHdr = req.headers["cookie"] ?? ""
            return sendResponse(
                fd: fd,
                status: "200 OK",
                headers: ["Content-Type": "text/plain", "Connection": connHeader],
                body: Array("cookies:\(cookieHdr)".utf8)
            )

        case "/beacon":
            state.withLock { $0.beaconPayloads.append(Data(req.body)) }
            return sendResponse(
                fd: fd,
                status: "204 No Content",
                headers: ["Connection": connHeader],
                body: []
            )

        case "/redirect-cross-origin":
            // Redirect to localhost (distinct origin host vs 127.0.0.1) to test sensitive header stripping
            return sendResponse(
                fd: fd,
                status: "302 Found",
                headers: [
                    "Location": "http://localhost:\(port)/redirect-target",
                    "Connection": connHeader,
                ],
                body: []
            )

        case "/redirect-target":
            state.withLock { $0.lastRedirectAuthHeader = req.headers["authorization"] }
            let auth = req.headers["authorization"] ?? "STRIPPED"
            return sendResponse(
                fd: fd,
                status: "200 OK",
                headers: ["Content-Type": "text/plain", "Connection": connHeader],
                body: Array("auth:\(auth)".utf8)
            )

        case "/redirect-loop":
            return sendResponse(
                fd: fd,
                status: "302 Found",
                headers: ["Location": "http://127.0.0.1:\(port)/redirect-loop", "Connection": connHeader],
                body: []
            )

        case "/protected":
            let expected = "Basic " + Data("alice:s3cr3t".utf8).base64EncodedString()
            if req.headers["authorization"] == expected {
                return sendResponse(
                    fd: fd,
                    status: "200 OK",
                    headers: ["Content-Type": "text/plain", "Connection": connHeader],
                    body: Array("secret-unlocked".utf8)
                )
            }
            return sendResponse(
                fd: fd,
                status: "401 Unauthorized",
                headers: [
                    "WWW-Authenticate": "Basic realm=\"nv-test\"",
                    "Content-Type": "text/plain",
                    "Connection": connHeader,
                ],
                body: Array("auth-required".utf8)
            )

        default:
            return sendResponse(
                fd: fd,
                status: "404 Not Found",
                headers: ["Content-Type": "text/plain", "Connection": connHeader],
                body: Array("not-found".utf8)
            )
        }
    }

    private func sendResponse(
        fd: Int32,
        status: String,
        headers: [String: String],
        body: [UInt8]
    ) -> Bool {
        var raw = "HTTP/1.1 \(status)\r\n"
        for (k, v) in headers { raw += "\(k): \(v)\r\n" }
        raw += "Content-Length: \(body.count)\r\n\r\n"
        var out = Array(raw.utf8)
        out.append(contentsOf: body)
        return writeAll(fd: fd, bytes: out)
    }

    private func writeAll(fd: Int32, bytes: [UInt8]) -> Bool {
        bytes.withUnsafeBufferPointer { ptr in
            guard let base = ptr.baseAddress else { return true }
            var sent = 0
            while sent < ptr.count {
                let w = write(fd, base.advanced(by: sent), ptr.count - sent)
                if w <= 0 { return false }
                sent += w
            }
            return true
        }
    }

    private func findHeaderEnd(in bytes: [UInt8]) -> Int? {
        guard bytes.count >= 4 else { return nil }
        for i in 0...(bytes.count - 4) {
            if bytes[i] == 13 && bytes[i + 1] == 10 && bytes[i + 2] == 13 && bytes[i + 3] == 10 {
                return i
            }
        }
        return nil
    }

    private func findCrlf(in bytes: [UInt8], from start: Int) -> Int? {
        guard bytes.count >= start + 2 else { return nil }
        for i in start...(bytes.count - 2) {
            if bytes[i] == 13 && bytes[i + 1] == 10 {
                return i
            }
        }
        return nil
    }

    private func sha256Hex(_ bytes: [UInt8]) -> String {
        SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
    }
}

private struct UncheckedBox<T>: @unchecked Sendable {
    let value: T
    init(_ value: T) { self.value = value }
}
