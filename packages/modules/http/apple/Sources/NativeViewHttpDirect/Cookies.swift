import Foundation
import NativeViewHost
#if canImport(WebKit) && (os(macOS) || os(iOS) || os(visionOS))
import WebKit
#endif

/// Cookie storage of a session, its file, and the web views that share it.
internal enum SessionCookies {
    /// Whether these cookies live in the storage every session and the system's transfer service see.
    static func isShared(_ cfg: HttpCookieConfig) -> Bool {
        switch cfg.mode {
        case .disabled, .ephemeral: false
        case .persistent: cfg.storagePath?.isEmpty ?? true
        case .sharedWithWebView: true
        }
    }

    static func buildCookieStorage(from cfg: HttpCookieConfig) -> HTTPCookieStorage? {
        if isShared(cfg) { return .shared }
        if cfg.mode == .disabled { return nil }
        // An ephemeral configuration vends a fresh storage in memory.
        let isolated = URLSessionConfiguration.ephemeral.httpCookieStorage
        if cfg.mode == .persistent, let path = cfg.storagePath, let isolated {
            loadPersistedCookies(from: path, into: isolated)
        }
        return isolated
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
            throw failure(.invalidArg)
        }
        let domain = cookie.domain ?? url.host ?? ""
        guard !domain.isEmpty else {
            throw failure(.invalidArg)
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
            throw failure(.invalidArg)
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
}
