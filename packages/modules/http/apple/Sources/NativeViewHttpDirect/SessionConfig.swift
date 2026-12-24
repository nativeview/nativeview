import Foundation
import NativeViewHost

/// Checks an `HttpSessionConfig` and expresses it as `URLSessionConfiguration`s.
internal enum SessionConfigBuilder {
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

    /// Rejects what `URLSession` cannot do as asked, so that no setting is dropped silently.
    static func validateSessionConfig(_ config: HttpSessionConfig) throws {
        // `URLSession` resolves names itself, so no address policy can be enforced.
        guard config.engine == .platform, config.ssrfPolicy == .allowAll else {
            throw failure(.unsupported)
        }
        let isIdentified = config.backgroundSessionId.map {
            !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        guard config.tls.minVersion == .tls12 || config.tls.maxVersion == .tls13,
              config.tls.spkiSha256Pins.allSatisfy(AppleTlsTrust.isValid),
              config.tls.extraCaPem.allSatisfy({ AppleTlsTrust.certificates(in: $0) != nil }),
              isIdentified != false
        else {
            throw failure(.invalidArg)
        }
        try config.defaultHeaders.forEach(RequestRules.validate)
        if let agent = config.userAgent {
            try RequestRules.validate(HttpHeader(name: "User-Agent", value: agent))
        }
    }

    static func buildForegroundConfiguration(
        from config: HttpSessionConfig
    ) throws -> (URLSessionConfiguration, URLCache?, HTTPCookieStorage?) {
        let cfg = URLSessionConfiguration.default
        let cache = buildCache(from: config.cache)
        cfg.urlCache = cache
        cfg.requestCachePolicy = mapCachePolicy(config.cache.policy)
        cfg.waitsForConnectivity = config.constraints.waitsForConnectivity
        let cookies = SessionCookies.buildCookieStorage(from: config.cookies)
        try applyCommon(config, cookies: cookies, to: cfg)
        return (cfg, cache, cookies)
    }

    /// The system carries these transfers in a process of its own. It knows only the shared cookie
    /// storage; `BackgroundTransfers.admit` refuses transfers that would need another one.
    static func buildBackgroundConfiguration(
        identifier: String,
        discretionary: Bool,
        from config: HttpSessionConfig
    ) throws -> URLSessionConfiguration {
        let cfg = URLSessionConfiguration.background(withIdentifier: identifier)
        cfg.isDiscretionary = discretionary
        cfg.sessionSendsLaunchEvents = true
        let cookies = SessionCookies.isShared(config.cookies) ? HTTPCookieStorage.shared : nil
        try applyCommon(config, cookies: cookies, to: cfg)
        return cfg
    }

    private static func applyCommon(
        _ config: HttpSessionConfig,
        cookies: HTTPCookieStorage?,
        to cfg: URLSessionConfiguration
    ) throws {
        cfg.httpCookieStorage = cookies
        cfg.httpShouldSetCookies = cookies != nil
        cfg.httpCookieAcceptPolicy = cookies == nil ? .never : .onlyFromMainDocumentDomain
        // Every request sets its own idle limit except downloads continued from resume data.
        cfg.timeoutIntervalForRequest = TimeLimits.transferIdle
        applyTlsBounds(config.tls, to: cfg)
        try applyProxy(config.proxy, to: cfg)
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
            cfg.connectionProxyDictionary = ManualProxy.direct
        case .manual(_, _, _, let bypassHosts):
            cfg.connectionProxyDictionary = try ManualProxy(proxy)?.settings(bypassing: bypassHosts)
        }
    }
}
