import Foundation
import NativeViewHost
import Security
#if canImport(WebKit) && (os(macOS) || os(iOS) || os(visionOS))
import WebKit
#endif

/// Builds `URLSessionConfiguration`, `URLRequest`, `URLCache`, `HTTPCookieStorage`, and
/// redirect/header policies from `HttpSessionConfig` and `HttpRequest` using `NvHttpPolicy`.
internal enum SessionConfigBuilder {
    static let sensitiveRedirectHeaders: Set<String> = [
        "authorization",
        "proxy-authorization",
        "cookie",
    ]

    static func defaultSessionConfig() -> HttpSessionConfig {
        HttpSessionConfig(
            engine: .platform,
            ssrfPolicy: .allowAll,
            schemePolicy: .httpAndHttps,
            tls: HttpTlsConfig(
                minVersion: .tls12,
                maxVersion: .tls13,
                spkiSha256Pins: [],
                extraCaPem: [],
                clientIdentity: nil
            ),
            proxy: .system,
            cache: HttpCacheConfig(
                policy: .useProtocol,
                memoryCapacityBytes: 8 * 1024 * 1024,
                diskCapacityBytes: 32 * 1024 * 1024,
                diskPath: nil
            ),
            cookies: HttpCookieConfig(mode: .ephemeral, storagePath: nil),
            constraints: HttpNetworkConstraints(
                allowsCellular: true,
                allowsExpensive: true,
                allowsConstrained: true,
                waitsForConnectivity: false
            ),
            redirectPolicy: .follow(maxHops: UInt32(NvHttpPolicy.maxRedirects)),
            defaultHeaders: [],
            userAgent: nil,
            tracePropagation: .disabled,
            backgroundSessionId: nil
        )
    }

    static func validateSessionConfig(_ config: HttpSessionConfig) throws {
        if config.engine == .platform,
           config.ssrfPolicy == .blockNonGlobal || config.ssrfPolicy == .blockPrivate {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        if config.tls.minVersion == .tls13 && config.tls.maxVersion == .tls12 {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        for header in config.defaultHeaders {
            try validateHeader(header)
        }
        if case .manual(let urlStr, _, _, _) = config.proxy {
            guard let url = URL(string: urlStr), let host = url.host, !host.isEmpty else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        }
    }

    static func buildForegroundConfiguration(
        from config: HttpSessionConfig
    ) throws -> (URLSessionConfiguration, URLCache?, HTTPCookieStorage?) {
        let cfg = URLSessionConfiguration.default
        let cache = buildCache(from: config.cache)
        let cookies = buildCookieStorage(from: config.cookies)

        cfg.urlCache = cache
        cfg.requestCachePolicy = mapCachePolicy(config.cache.policy)
        cfg.httpCookieStorage = cookies
        cfg.httpShouldSetCookies = (config.cookies.mode != .disabled)
        cfg.httpCookieAcceptPolicy = (config.cookies.mode == .disabled) ? .never : .onlyFromMainDocumentDomain

        applyConstraints(config.constraints, to: cfg)
        applyTlsBounds(config.tls, to: cfg)
        try applyProxy(config.proxy, to: cfg)

        let timeoutSec = TimeInterval(NvHttpPolicy.defaultTimeoutMs) / 1000.0
        cfg.timeoutIntervalForRequest = timeoutSec
        cfg.timeoutIntervalForResource = max(timeoutSec * 4.0, 60.0)
        return (cfg, cache, cookies)
    }

    static func buildBackgroundConfiguration(
        identifier: String,
        sessionConfig: HttpSessionConfig,
        options: BackgroundTransferOptions,
        constraintsOverride: HttpNetworkConstraints?
    ) throws -> URLSessionConfiguration {
        let cfg = URLSessionConfiguration.background(withIdentifier: identifier)
        cfg.isDiscretionary = options.discretionary
        cfg.sessionSendsLaunchEvents = true

        var effectiveConstraints = constraintsOverride ?? sessionConfig.constraints
        if options.requiresUnmetered {
            effectiveConstraints.allowsExpensive = false
            effectiveConstraints.allowsCellular = false
        }
        applyConstraints(effectiveConstraints, to: cfg)
        applyTlsBounds(sessionConfig.tls, to: cfg)
        try applyProxy(sessionConfig.proxy, to: cfg)

        cfg.httpShouldSetCookies = (sessionConfig.cookies.mode != .disabled)
        return cfg
    }

    static func mapCachePolicy(_ policy: HttpCachePolicy) -> URLRequest.CachePolicy {
        switch policy {
        case .useProtocol:
            return .useProtocolCachePolicy
        case .reloadIgnoringCache:
            return .reloadIgnoringLocalCacheData
        case .returnCacheElseLoad:
            return .returnCacheDataElseLoad
        case .returnCacheDontLoad:
            return .returnCacheDataDontLoad
        case .noStore:
            return .reloadIgnoringLocalAndRemoteCacheData
        }
    }

    static func resolveMethod(method: HttpMethod, customMethod: String?) throws -> String {
        if let custom = customMethod {
            let trimmed = custom.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty,
                  trimmed.utf8.allSatisfy({ b in b > 0x20 && b < 0x7F && b != 0x3A })
            else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            return trimmed
        }
        switch method {
        case .get: return "GET"
        case .post: return "POST"
        case .put: return "PUT"
        case .patch: return "PATCH"
        case .delete: return "DELETE"
        case .head: return "HEAD"
        case .options: return "OPTIONS"
        }
    }

    static func validateUrl(_ rawUrl: String, schemePolicy: HttpSchemePolicy) throws -> URL {
        guard !rawUrl.isEmpty, rawUrl.utf8.count <= NvHttpPolicy.maxUrlBytes else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        guard let url = URL(string: rawUrl),
              let scheme = url.scheme?.lowercased(),
              (scheme == "http" || scheme == "https"),
              let host = url.host,
              !host.isEmpty
        else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        try validateSchemeForHost(scheme: scheme, host: host, policy: schemePolicy)
        return url
    }

    static func validateSchemeForHost(
        scheme: String,
        host: String,
        policy: HttpSchemePolicy
    ) throws {
        switch policy {
        case .httpsOnly:
            if scheme != "https" {
                throw DirectError.status(ModStatus.permissionDenied.rawValue)
            }
        case .httpAndHttps:
            if scheme != "http" && scheme != "https" {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
        case .httpsOrLoopbackHttp:
            if scheme == "https" { return }
            guard scheme == "http", isLoopbackHost(host) else {
                throw DirectError.status(ModStatus.permissionDenied.rawValue)
            }
        }
    }

    static func validateHeader(_ header: HttpHeader) throws {
        guard !header.name.isEmpty,
              header.name.utf8.allSatisfy({ b in b > 0x20 && b < 0x7F && b != 0x3A }),
              !header.value.contains("\r"),
              !header.value.contains("\n"),
              !header.value.utf8.contains(0)
        else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
    }

    static func buildUrlRequest(
        req: HttpRequest,
        sessionConfig: HttpSessionConfig,
        preparedBody: BodyStreamFactory.PreparedBody
    ) throws -> (urlRequest: URLRequest, effectiveCachePolicy: HttpCachePolicy) {
        let url = try validateUrl(req.url, schemePolicy: sessionConfig.schemePolicy)
        let methodStr = try resolveMethod(method: req.method, customMethod: req.customMethod)
        let cachePolicy = req.cachePolicyOverride ?? sessionConfig.cache.policy

        let timeoutMs = req.timeoutMs > 0 ? Int(req.timeoutMs) : NvHttpPolicy.defaultTimeoutMs
        var urlReq = URLRequest(
            url: url,
            cachePolicy: mapCachePolicy(cachePolicy),
            timeoutInterval: TimeInterval(timeoutMs) / 1000.0
        )
        urlReq.httpMethod = methodStr
        if url.scheme?.lowercased() == "https" {
            urlReq.assumesHTTP3Capable = true
        }

        var mergedHeaders: [HttpHeader] = []
        var seenLower: Set<String> = []
        for h in req.headers {
            try validateHeader(h)
            mergedHeaders.append(h)
            seenLower.insert(h.name.lowercased())
        }
        for h in sessionConfig.defaultHeaders where !seenLower.contains(h.name.lowercased()) {
            mergedHeaders.append(h)
            seenLower.insert(h.name.lowercased())
        }
        if let ua = sessionConfig.userAgent, !ua.isEmpty, !seenLower.contains("user-agent") {
            mergedHeaders.append(HttpHeader(name: "User-Agent", value: ua))
            seenLower.insert("user-agent")
        }
        if sessionConfig.tracePropagation == .w3cTraceContext, !seenLower.contains("traceparent") {
            mergedHeaders.append(HttpHeader(name: "traceparent", value: generateTraceparent()))
            seenLower.insert("traceparent")
        }
        if let ct = preparedBody.contentType, !seenLower.contains("content-type") {
            mergedHeaders.append(HttpHeader(name: "Content-Type", value: ct))
            seenLower.insert("content-type")
        }
        if let cl = preparedBody.contentLength, !seenLower.contains("content-length") {
            mergedHeaders.append(HttpHeader(name: "Content-Length", value: String(cl)))
            seenLower.insert("content-length")
        }

        for h in mergedHeaders {
            urlReq.addValue(h.value, forHTTPHeaderField: h.name)
        }

        if let inline = preparedBody.inlineData {
            urlReq.httpBody = inline
        } else if let makeStream = preparedBody.makeInputStream {
            urlReq.httpBodyStream = try makeStream()
        }

        return (urlReq, cachePolicy)
    }

    static func resolveRedirectPolicy(
        req: HttpRequest,
        sessionConfig: HttpSessionConfig
    ) -> (follow: Bool, maxHops: UInt32) {
        if let override = req.redirectPolicyOverride {
            switch override {
            case .manual:
                return (false, 0)
            case .follow(let maxHops):
                return (true, maxHops == 0 ? UInt32(NvHttpPolicy.maxRedirects) : maxHops)
            }
        }
        if !req.followRedirects {
            return (false, 0)
        }
        switch sessionConfig.redirectPolicy {
        case .manual:
            return (false, 0)
        case .follow(let maxHops):
            return (true, maxHops == 0 ? UInt32(NvHttpPolicy.maxRedirects) : maxHops)
        }
    }

    static func effectiveMaxResponseBytes(_ requested: UInt32) -> Int {
        let cap = NvHttpPolicy.maxResponseBytes
        if requested == 0 {
            return cap
        }
        return min(Int(requested), cap)
    }

    static func isCrossOrigin(from oldUrl: URL?, to newUrl: URL?) -> Bool {
        guard let oldUrl, let newUrl else { return true }
        let oldScheme = oldUrl.scheme?.lowercased() ?? ""
        let newScheme = newUrl.scheme?.lowercased() ?? ""
        if oldScheme != newScheme { return true }
        let oldHost = oldUrl.host?.lowercased() ?? ""
        let newHost = newUrl.host?.lowercased() ?? ""
        if oldHost != newHost { return true }
        let oldPort = oldUrl.port ?? (oldScheme == "https" ? 443 : 80)
        let newPort = newUrl.port ?? (newScheme == "https" ? 443 : 80)
        return oldPort != newPort
    }

    static func stripSensitiveHeaders(from request: URLRequest) -> URLRequest {
        var sanitized = request
        if let fields = sanitized.allHTTPHeaderFields {
            for key in fields.keys where sensitiveRedirectHeaders.contains(key.lowercased()) {
                sanitized.setValue(nil, forHTTPHeaderField: key)
            }
        }
        return sanitized
    }

    // MARK: - Cookie Mapping & WebView Sync

    static func toHttpCookie(_ c: HTTPCookie) -> HttpCookie {
        let expiresMs: Int64? = c.expiresDate.map { Int64(($0.timeIntervalSince1970 * 1000.0).rounded()) }
        let sameSite: HttpCookieSameSite
        switch c.sameSitePolicy {
        case .sameSiteStrict:
            sameSite = .strict
        case .sameSiteLax:
            sameSite = .lax
        default:
            if let raw = c.sameSitePolicy?.rawValue.lowercased(), raw == "none" {
                sameSite = .crossSite
            } else {
                sameSite = .lax
            }
        }
        return HttpCookie(
            name: c.name,
            value: c.value,
            domain: c.domain,
            path: c.path,
            expiresUnixMs: expiresMs,
            maxAgeSecs: nil,
            secure: c.isSecure,
            httpOnly: c.isHTTPOnly,
            sameSite: sameSite
        )
    }

    static func fromHttpCookie(_ cookie: HttpCookie, url: URL) throws -> HTTPCookie {
        guard !cookie.name.isEmpty,
              !cookie.name.contains("\r"), !cookie.name.contains("\n"),
              !cookie.value.contains("\r"), !cookie.value.contains("\n")
        else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        let domain = cookie.domain ?? url.host ?? ""
        guard !domain.isEmpty else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        var props: [HTTPCookiePropertyKey: Any] = [
            .name: cookie.name,
            .value: cookie.value,
            .domain: domain,
            .path: cookie.path ?? "/",
            .originURL: url,
        ]
        if let maxAge = cookie.maxAgeSecs {
            props[.maximumAge] = String(maxAge)
        } else if let expMs = cookie.expiresUnixMs {
            props[.expires] = Date(timeIntervalSince1970: Double(expMs) / 1000.0)
        }
        if cookie.secure {
            props[.secure] = "TRUE"
        }
        if cookie.httpOnly {
            props[HTTPCookiePropertyKey("HttpOnly")] = "TRUE"
        }
        switch cookie.sameSite {
        case .lax:
            props[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteLax
        case .strict:
            props[.sameSitePolicy] = HTTPCookieStringPolicy.sameSiteStrict
        case .crossSite:
            props[.sameSitePolicy] = HTTPCookieStringPolicy(rawValue: "None")
        }
        guard let created = HTTPCookie(properties: props) else {
            throw DirectError.status(ModStatus.invalidArg.rawValue)
        }
        return created
    }

    static func syncSetCookieToWebView(_ cookie: HTTPCookie) {
        #if canImport(WebKit) && (os(macOS) || os(iOS) || os(visionOS))
        Task { @MainActor in
            await WKWebsiteDataStore.default().httpCookieStore.setCookie(cookie)
        }
        #else
        _ = cookie
        #endif
    }

    static func syncClearCookiesInWebView() {
        #if canImport(WebKit) && (os(macOS) || os(iOS) || os(visionOS))
        Task { @MainActor in
            let store = WKWebsiteDataStore.default().httpCookieStore
            let cookies = await store.allCookies()
            for c in cookies {
                await store.deleteCookie(c)
            }
        }
        #endif
    }

    // MARK: - Private Config Helpers

    private static func buildCache(from cfg: HttpCacheConfig) -> URLCache? {
        if cfg.policy == .noStore || (cfg.memoryCapacityBytes == 0 && cfg.diskCapacityBytes == 0) {
            return nil
        }
        let memCap = Int(min(cfg.memoryCapacityBytes, UInt64(Int.max)))
        let diskCap = Int(min(cfg.diskCapacityBytes, UInt64(Int.max)))
        let dirUrl: URL? = cfg.diskPath.flatMap { $0.isEmpty ? nil : URL(fileURLWithPath: $0) }
        return URLCache(memoryCapacity: memCap, diskCapacity: diskCap, directory: dirUrl)
    }

    private static func buildCookieStorage(from cfg: HttpCookieConfig) -> HTTPCookieStorage? {
        switch cfg.mode {
        case .disabled:
            return nil
        case .ephemeral:
            // Ephemeral URLSessionConfiguration vends a fresh isolated in-memory HTTPCookieStorage.
            return URLSessionConfiguration.ephemeral.httpCookieStorage
        case .persistent:
            if let path = cfg.storagePath, !path.isEmpty {
                let isolated = URLSessionConfiguration.ephemeral.httpCookieStorage
                if let isolated {
                    loadPersistedCookies(from: path, into: isolated)
                }
                return isolated
            }
            return HTTPCookieStorage.shared
        case .sharedWithWebView:
            return HTTPCookieStorage.shared
        }
    }

    static func persistCookiesIfNeeded(_ storage: HTTPCookieStorage?, config: HttpCookieConfig) {
        guard config.mode == .persistent,
              let path = config.storagePath, !path.isEmpty,
              let cookies = storage?.cookies
        else { return }
        let serialized: [[String: Any]] = cookies.compactMap { cookie in
            guard let props = cookie.properties else { return nil }
            var dict: [String: Any] = [:]
            for (k, v) in props {
                if v is String || v is NSNumber || v is Date {
                    dict[k.rawValue] = v
                }
            }
            return dict
        }
        if let data = try? PropertyListSerialization.data(
            fromPropertyList: serialized,
            format: .binary,
            options: 0
        ) {
            let url = URL(fileURLWithPath: path)
            try? FileManager.default.createDirectory(
                at: url.deletingLastPathComponent(),
                withIntermediateDirectories: true
            )
            try? data.write(to: url, options: .atomic)
        }
    }

    private static func loadPersistedCookies(from path: String, into storage: HTTPCookieStorage) {
        let url = URL(fileURLWithPath: path)
        guard let data = try? Data(contentsOf: url),
              let arr = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [[String: Any]]
        else { return }
        for raw in arr {
            var props: [HTTPCookiePropertyKey: Any] = [:]
            for (k, v) in raw {
                props[HTTPCookiePropertyKey(rawValue: k)] = v
            }
            if let cookie = HTTPCookie(properties: props) {
                storage.setCookie(cookie)
            }
        }
    }

    private static func applyConstraints(_ constraints: HttpNetworkConstraints, to cfg: URLSessionConfiguration) {
        cfg.allowsCellularAccess = constraints.allowsCellular
        cfg.allowsExpensiveNetworkAccess = constraints.allowsExpensive
        cfg.allowsConstrainedNetworkAccess = constraints.allowsConstrained
        cfg.waitsForConnectivity = constraints.waitsForConnectivity
    }

    private static func applyTlsBounds(_ tls: HttpTlsConfig, to cfg: URLSessionConfiguration) {
        cfg.tlsMinimumSupportedProtocolVersion = (tls.minVersion == .tls13) ? .TLSv13 : .TLSv12
        cfg.tlsMaximumSupportedProtocolVersion = (tls.maxVersion == .tls12) ? .TLSv12 : .TLSv13
    }

    private static func applyProxy(_ proxy: HttpProxyConfig, to cfg: URLSessionConfiguration) throws {
        switch proxy {
        case .system:
            // Leave connectionProxyDictionary nil to inherit OS system + PAC proxy configuration.
            cfg.connectionProxyDictionary = nil
        case .direct:
            cfg.connectionProxyDictionary = [
                "HTTPEnable": 0,
                "HTTPSEnable": 0,
                "SOCKSEnable": 0,
                "ProxyAutoConfigEnable": 0,
                "ProxyAutoDiscoveryEnable": 0,
            ]
        case .manual(let urlStr, _, _, let bypassHosts):
            guard let url = URL(string: urlStr), let host = url.host, !host.isEmpty else {
                throw DirectError.status(ModStatus.invalidArg.rawValue)
            }
            let scheme = (url.scheme ?? "http").lowercased()
            let defaultPort = scheme.hasPrefix("socks") ? 1080 : (scheme == "https" ? 443 : 8080)
            let port = url.port ?? defaultPort
            var dict: [AnyHashable: Any] = [:]
            if scheme.hasPrefix("socks") {
                dict["SOCKSEnable"] = 1
                dict["SOCKSProxy"] = host
                dict["SOCKSPort"] = port
            } else {
                dict["HTTPEnable"] = 1
                dict["HTTPProxy"] = host
                dict["HTTPPort"] = port
                dict["HTTPSEnable"] = 1
                dict["HTTPSProxy"] = host
                dict["HTTPSPort"] = port
            }
            if !bypassHosts.isEmpty {
                dict["ExceptionsList"] = bypassHosts
            }
            cfg.connectionProxyDictionary = dict
        }
    }

    private static func isLoopbackHost(_ host: String) -> Bool {
        let lower = host.lowercased()
        return lower == "localhost"
            || lower == "::1"
            || lower == "[::1]"
            || lower.hasPrefix("127.")
    }

    private static func generateTraceparent() -> String {
        var traceBytes = [UInt8](repeating: 0, count: 16)
        var spanBytes = [UInt8](repeating: 0, count: 8)
        for i in 0..<traceBytes.count { traceBytes[i] = UInt8.random(in: 0...255) }
        for i in 0..<spanBytes.count { spanBytes[i] = UInt8.random(in: 0...255) }
        if traceBytes.allSatisfy({ $0 == 0 }) { traceBytes[15] = 1 }
        if spanBytes.allSatisfy({ $0 == 0 }) { spanBytes[7] = 1 }
        let hex: ([UInt8]) -> String = { $0.map { String(format: "%02x", $0) }.joined() }
        return "00-\(hex(traceBytes))-\(hex(spanBytes))-01"
    }
}
