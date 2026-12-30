import CryptoKit
import Foundation
import NativeViewHost

internal func failure(_ status: ModStatus) -> DirectError {
    .status(status.rawValue)
}

/// URL, header, and redirect rules shared by requests, streams, and transfers.
internal enum RequestRules {
    /// Set by the engine itself, so that callers cannot smuggle a conflicting value.
    private static let framing: Set<String> = ["host", "connection", "transfer-encoding", "content-length"]
    private static let tokenBytes = Set("!#$%&'*+-.^_`|~0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".utf8)

    // MARK: - URLs

    static func url(_ raw: String, policy: HttpSchemePolicy) throws -> URL {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, text.utf8.count <= NvHttpPolicy.maxUrlBytes,
              text.utf8.allSatisfy({ $0 > 0x20 && $0 != 0x7F }),
              let colon = text.firstIndex(of: ":")
        else {
            throw failure(.invalidArg)
        }
        guard ["http", "https"].contains(text[..<colon].lowercased()) else {
            throw failure(.permissionDenied)
        }
        let rest = text[text.index(after: colon)...]
        let authority = rest.dropFirst(2).prefix { !"/?#".contains($0) }
        guard rest.hasPrefix("//"), !authority.contains(where: { "@\\".contains($0) }), let url = URL(string: text)
        else {
            throw failure(.invalidArg)
        }
        try check(url, policy: policy)
        return url
    }

    /// Applies the rules that every requested and redirected URL has to satisfy.
    static func check(_ url: URL, policy: HttpSchemePolicy) throws {
        let scheme = url.scheme?.lowercased()
        guard scheme == "http" || scheme == "https" else { throw failure(.permissionDenied) }
        guard let host = url.host, !host.isEmpty, url.user == nil, url.password == nil, url.port != 0 else {
            throw failure(.invalidArg)
        }
        let permitted = switch policy {
        case .httpAndHttps: true
        case .httpsOnly: scheme == "https"
        case .httpsOrLoopbackHttp: scheme == "https" || isLoopback(host)
        }
        guard permitted else { throw failure(.permissionDenied) }
    }

    /// `localhost`, `127.0.0.0/8`, `::1`, or an IPv4-mapped loopback address; never a name that only
    /// looks like one of them.
    static func isLoopback(_ host: String) -> Bool {
        let host = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        if host.lowercased() == "localhost" { return true }
        var v4 = in_addr()
        if inet_pton(AF_INET, host, &v4) == 1 {
            return withUnsafeBytes(of: v4) { $0[0] == 127 }
        }
        var v6 = in6_addr()
        guard inet_pton(AF_INET6, host, &v6) == 1 else { return false }
        return withUnsafeBytes(of: v6) { bytes in
            let isMapped = bytes[..<10].allSatisfy { $0 == 0 } && bytes[10] == 0xFF && bytes[11] == 0xFF
            return bytes.elementsEqual([UInt8](repeating: 0, count: 15) + [1]) || (isMapped && bytes[12] == 127)
        }
    }

    // MARK: - Requests

    static func method(_ method: HttpMethod, custom: String? = nil) throws -> String {
        if let custom {
            let token = custom.trimmingCharacters(in: .whitespacesAndNewlines)
            guard isToken(token) else { throw failure(.invalidArg) }
            return token
        }
        return String(describing: method).uppercased()
    }

    static func validate(_ header: HttpHeader) throws {
        guard isToken(header.name), header.value.utf8.allSatisfy({ ($0 >= 0x20 || $0 == 0x09) && $0 != 0x7F }) else {
            throw failure(.invalidArg)
        }
    }

    private static func isToken(_ text: String) -> Bool {
        !text.isEmpty && text.utf8.allSatisfy(tokenBytes.contains)
    }

    /// Request headers completed with the session's defaults, user agent, and trace context.
    static func headers(_ own: [HttpHeader], config: HttpSessionConfig) throws -> [HttpHeader] {
        try own.forEach(validate)
        var merged = own.filter { !framing.contains($0.name.lowercased()) }
        var names = Set(merged.map { $0.name.lowercased() }).union(framing)
        func addMissing(_ name: String, _ value: @autoclosure () -> String) {
            if names.insert(name.lowercased()).inserted {
                merged.append(HttpHeader(name: name, value: value()))
            }
        }
        for header in config.defaultHeaders { addMissing(header.name, header.value) }
        if let agent = config.userAgent, !agent.isEmpty { addMissing("User-Agent", agent) }
        if config.tracePropagation == .w3cTraceContext { addMissing("traceparent", traceparent()) }
        return merged
    }

    static func request(
        url: String,
        method: String,
        headers own: [HttpHeader],
        body: BodyStreamFactory.PreparedBody? = nil,
        constraints: HttpNetworkConstraints? = nil,
        cachePolicy: URLRequest.CachePolicy,
        idle: TimeInterval,
        config: HttpSessionConfig
    ) throws -> URLRequest {
        let url = try Self.url(url, policy: config.schemePolicy)
        var request = URLRequest(url: url, cachePolicy: cachePolicy, timeoutInterval: idle)
        request.httpMethod = method
        request.assumesHTTP3Capable = url.scheme?.lowercased() == "https"
        // The system combines these with the session's configuration, which therefore permits everything.
        let constraints = constraints ?? config.constraints
        request.allowsCellularAccess = constraints.allowsCellular
        request.allowsExpensiveNetworkAccess = constraints.allowsExpensive
        request.allowsConstrainedNetworkAccess = constraints.allowsConstrained
        for header in try headers(own, config: config) {
            request.addValue(header.value, forHTTPHeaderField: header.name)
        }
        if let type = body?.contentType, request.value(forHTTPHeaderField: "Content-Type") == nil {
            request.setValue(type, forHTTPHeaderField: "Content-Type")
        }
        if let length = body?.contentLength {
            request.setValue(String(length), forHTTPHeaderField: "Content-Length")
        }
        return request
    }

    /// Tells whether two requests ask for the same thing in the same way. `salt` keeps the credentials
    /// in the headers from being guessed.
    static func fingerprint(of request: URLRequest, salt: String) -> Data {
        var hash = SHA256()
        func add(_ part: String) { hash.update(data: Data("\(part.utf8.count):\(part)".utf8)) }
        add(salt)
        add(request.httpMethod ?? "")
        add(request.url?.absoluteString ?? "")
        add("\(request.allowsCellularAccess)\(request.allowsExpensiveNetworkAccess)\(request.allowsConstrainedNetworkAccess)")
        let fields = (request.allHTTPHeaderFields ?? [:]).map { ($0.key.lowercased(), $0.value) }
        for (name, value) in fields.sorted(by: { $0.0 < $1.0 }) where name != "traceparent" {
            add(name)
            add(value)
        }
        return Data(hash.finalize())
    }

    private static func traceparent() -> String {
        /// The all-zero identifier is reserved.
        func hex(words: Int) -> String {
            (0..<words).map { _ in String(format: "%016llx", UInt64.random(in: 1...UInt64.max)) }.joined()
        }
        return "00-\(hex(words: 2))-\(hex(words: 1))-01"
    }

    // MARK: - Redirects

    /// Redirects to follow, or `nil` to hand a 3xx response to the caller.
    static func redirectLimit(for req: HttpRequest, config: HttpSessionConfig) -> UInt32? {
        redirectLimit(req.redirectPolicyOverride ?? (req.followRedirects ? config.redirectPolicy : .manual))
    }

    static func redirectLimit(_ policy: HttpRedirectPolicy) -> UInt32? {
        if case .follow(let maxHops) = policy { maxHops } else { nil }
    }

    /// The request that follows a redirect with `status`. `URLSession` drops credentials even when the
    /// origin stays the same, keeps validators when it changes, and keeps the headers of a body that it
    /// dropped; this does neither.
    static func redirected(
        _ current: URLRequest?, to next: URLRequest, status: Int, policy: HttpSchemePolicy
    ) throws -> URLRequest {
        guard let url = next.url else { throw failure(.invalidArg) }
        try check(url, policy: policy)
        var request = next
        if isSameOrigin(current?.url, url) {
            // Not cookies: the redirect may just have changed them.
            for name in ["Authorization", "Proxy-Authorization"] where next.value(forHTTPHeaderField: name) == nil {
                request.setValue(current?.value(forHTTPHeaderField: name), forHTTPHeaderField: name)
            }
        } else {
            for name in NvHttpPolicy.originBoundHeaders { request.setValue(nil, forHTTPHeaderField: name) }
        }
        if status == 303 || next.httpMethod != current?.httpMethod {
            for name in NvHttpPolicy.bodyBoundHeaders { request.setValue(nil, forHTTPHeaderField: name) }
        }
        // The system makes a GET of it, which would load what nobody asked for.
        if current?.httpMethod == "HEAD" { request.httpMethod = "HEAD" }
        return request
    }

    static func isSameOrigin(_ a: URL?, _ b: URL?) -> Bool {
        guard let a, let b else { return false }
        func origin(_ url: URL) -> [String] {
            let scheme = url.scheme?.lowercased() ?? ""
            return [scheme, url.host?.lowercased() ?? "", "\(url.port ?? (scheme == "https" ? 443 : 80))"]
        }
        return origin(a) == origin(b)
    }
}
