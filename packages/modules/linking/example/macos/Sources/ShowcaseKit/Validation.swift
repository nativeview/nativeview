import Foundation
import NativeViewLinkingApple

/// Single-sourced linking policy caps read directly from generated `NvDeepLinkPolicy`.
public enum LinkingPolicyLimits {
    public static let maxUrlBytes: Int = NvDeepLinkPolicy.maxUrlBytes
    public static let maxQueueDepth: Int = NvDeepLinkPolicy.maxPendingUrls
}

/// Selectable URL preset exercising safe external links and custom app schemes.
public struct UrlPreset: Identifiable, Sendable {
    public let id: String
    public let label: String
    public let url: String
    public let summary: String

    public static let all: [UrlPreset] = [
        UrlPreset(
            id: "preset-https",
            label: "Docs (https)",
            url: "https://nativeview.org/docs",
            summary: "External HTTPS URL handled by the default browser."
        ),
        UrlPreset(
            id: "preset-mailto",
            label: "Support (mailto)",
            url: "mailto:hello@nativeview.org",
            summary: "External mailto: URL handled by the default mail client."
        ),
        UrlPreset(
            id: "preset-custom",
            label: "Custom (nvdemo://)",
            url: "nvdemo://workspace/item/42?tab=details",
            summary: "Custom application scheme routed through LaunchServices or the in-memory driver."
        ),
        UrlPreset(
            id: "preset-app-link",
            label: "Deep Link (nv://)",
            url: "nv://inbox/welcome-42",
            summary: "App-internal deep link scheme used for inbound queue routing."
        ),
    ]
}

/// Dangerous schemes blocked by outgoing URL policy before invoking OS launchers.
public let blockedUrlSchemes: Set<String> = [
    "file",
    "javascript",
    "vbscript",
    "data",
    "cmd",
    "shell",
    "ms-msdt",
    "search-ms",
    "ms-cxh",
    "mhtml",
    "jscript",
    "wsh",
    "powershell",
]

/// Structured URL policy rejection error returned by showcase validation helpers.
public enum UrlValidationError: Error, Equatable, Sendable {
    case empty
    case exceedsMaxBytes(actual: Int, max: Int)
    case controlOrWhitespace
    case missingScheme
    case invalidScheme
    case missingTarget
    case missingAuthority(scheme: String)
    case blockedScheme(String)
    case backslashBeforeQuery

    public var message: String {
        switch self {
        case .empty:
            return "URL must not be empty."
        case let .exceedsMaxBytes(actual, max):
            return "URL length \(actual) bytes exceeds NvDeepLinkPolicy.maxUrlBytes (\(max) bytes)."
        case .controlOrWhitespace:
            return "URL must not contain NUL, ASCII control bytes, or interior whitespace."
        case .missingScheme:
            return "URL must include a scheme followed by ':'."
        case .invalidScheme:
            return "URL scheme must match RFC 3986 ALPHA *( ALPHA / DIGIT / '+' / '-' / '.' )."
        case .missingTarget:
            return "URL must include a non-empty target after ':'."
        case let .missingAuthority(scheme):
            return "\(scheme) URL requires an authority host (e.g. \(scheme)://example.com)."
        case let .blockedScheme(scheme):
            return "Blocked URL scheme '\(scheme):' is refused by outgoing link policy."
        case .backslashBeforeQuery:
            return "URL authority/path must not contain backslashes before '?' or '#'."
        }
    }
}

private func isAsciiTrimByte(_ byte: UInt8) -> Bool {
    byte == 0x20 || byte == 0x09 || byte == 0x0A || byte == 0x0C || byte == 0x0D
}

private func isAsciiAlpha(_ byte: UInt8) -> Bool {
    (byte >= 0x41 && byte <= 0x5A) || (byte >= 0x61 && byte <= 0x7A)
}

private func isAsciiDigit(_ byte: UInt8) -> Bool {
    byte >= 0x30 && byte <= 0x39
}

private func hasBackslashBeforeQueryOrFragment(_ url: String, colonIndex: Int) -> Bool {
    let bytes = Array(url.utf8)
    guard colonIndex + 1 < bytes.count else { return false }
    for b in bytes[(colonIndex + 1)...] {
        if b == 0x3F || b == 0x23 { // '?' or '#'
            return false
        }
        if b == 0x5C { // '\'
            return true
        }
    }
    return false
}

/// Validates a deep-link URL against the shared linking contract (`NvDeepLinkPolicy.maxUrlBytes`,
/// ASCII whitespace trimming, no NUL/control/interior whitespace, RFC 3986 scheme, non-empty target).
public func validateDeepLinkUrl(_ raw: String) -> Result<String, UrlValidationError> {
    let bytes = Array(raw.utf8)
    var start = 0
    var end = bytes.count
    while start < end && isAsciiTrimByte(bytes[start]) {
        start += 1
    }
    while end > start && isAsciiTrimByte(bytes[end - 1]) {
        end -= 1
    }
    let len = end - start
    if len == 0 {
        return .failure(.empty)
    }
    if len > LinkingPolicyLimits.maxUrlBytes {
        return .failure(.exceedsMaxBytes(actual: len, max: LinkingPolicyLimits.maxUrlBytes))
    }

    var colon: Int?
    for i in start..<end {
        let b = bytes[i]
        if b <= 0x20 || b == 0x7F {
            return .failure(.controlOrWhitespace)
        }
        if colon == nil && b == 0x3A {
            colon = i - start
        }
    }

    guard let colonIndex = colon else {
        return .failure(.missingScheme)
    }
    if colonIndex == 0 || !isAsciiAlpha(bytes[start]) {
        return .failure(.invalidScheme)
    }
    for i in 1..<colonIndex {
        let b = bytes[start + i]
        if !(isAsciiAlpha(b) || isAsciiDigit(b) || b == 0x2B || b == 0x2D || b == 0x2E) {
            return .failure(.invalidScheme)
        }
    }
    if colonIndex + 1 >= len {
        return .failure(.missingTarget)
    }

    let trimmed = String(decoding: bytes[start..<end], as: UTF8.self)
    return .success(trimmed)
}

/// Validates an outgoing URL, enforcing the shared contract plus HTTP(S) authority and blocked-scheme rules.
public func validateOutgoingUrl(
    _ raw: String,
    denyBlockedSchemes: Bool = true
) -> Result<String, UrlValidationError> {
    switch validateDeepLinkUrl(raw) {
    case let .failure(err):
        return .failure(err)
    case let .success(trimmed):
        guard let colonOffset = trimmed.utf8.firstIndex(of: 0x3A) else {
            return .failure(.missingScheme)
        }
        let colonInt = trimmed.utf8.distance(from: trimmed.utf8.startIndex, to: colonOffset)
        let scheme = String(trimmed[..<colonOffset]).lowercased()
        let rest = String(trimmed[trimmed.index(after: colonOffset)...])

        if scheme == "http" || scheme == "https" {
            guard rest.hasPrefix("//"),
                  let parsed = URL(string: trimmed),
                  let host = parsed.host,
                  !host.isEmpty
            else {
                return .failure(.missingAuthority(scheme: scheme))
            }
        }

        if denyBlockedSchemes {
            if scheme.count < 2 || blockedUrlSchemes.contains(scheme) {
                return .failure(.blockedScheme(scheme))
            }
            if hasBackslashBeforeQueryOrFragment(trimmed, colonIndex: colonInt) {
                return .failure(.backslashBeforeQuery)
            }
        }
        return .success(trimmed)
    }
}

/// Policy rejection probes exercising `NvDeepLinkPolicy` limits and scheme/syntax validation.
public enum InvalidUrlProbe: String, CaseIterable, Identifiable, Sendable {
    case blockedJavascript = "Blocked: javascript:"
    case blockedFile = "Blocked: file://"
    case blockedData = "Blocked: data:"
    case oversizeUrl = "Oversize (> maxUrlBytes)"
    case embeddedNul = "Embedded NUL Byte"
    case controlByte = "ASCII Control Byte"
    case interiorSpace = "Interior Whitespace"
    case missingScheme = "Missing Scheme"
    case emptyUrl = "Empty / Spaces"
    case backslashPath = "Backslash Path"

    public var id: String { rawValue }

    /// Whether this probe tests a blocked scheme rather than raw contract syntax.
    public var isBlockedSchemeProbe: Bool {
        switch self {
        case .blockedJavascript, .blockedFile, .blockedData, .backslashPath:
            return true
        case .oversizeUrl, .embeddedNul, .controlByte, .interiorSpace, .missingScheme, .emptyUrl:
            return false
        }
    }

    public func makeUrl() -> String {
        switch self {
        case .blockedJavascript:
            return "javascript:alert(1)"
        case .blockedFile:
            return "file:///etc/passwd"
        case .blockedData:
            return "data:text/html,<script>alert(1)</script>"
        case .oversizeUrl:
            let prefix = "https://example.com/"
            let fillCount = max(1, LinkingPolicyLimits.maxUrlBytes - prefix.utf8.count + 1)
            return prefix + String(repeating: "a", count: fillCount)
        case .embeddedNul:
            return "https://example.com/a\0b"
        case .controlByte:
            return "https://example.com/tab\there"
        case .interiorSpace:
            return "https://example.com/has space"
        case .missingScheme:
            return "relative/path/without-scheme"
        case .emptyUrl:
            return "   \t\n  "
        case .backslashPath:
            return #"nvdemo://host\unc"#
        }
    }
}
