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
            summary: "Custom application scheme routed through the OS handler or the in-memory driver."
        ),
        UrlPreset(
            id: "preset-app-link",
            label: "Deep Link (nv://)",
            url: "nv://inbox/welcome-42",
            summary: "App-internal deep link scheme used for inbound queue routing."
        ),
    ]
}

/// Structured URL policy rejection error re-exported from `NativeViewLinkingApple`.
public typealias UrlValidationError = LinkingUrlValidationError

/// Validates a deep-link URL against the shared linking contract via `NativeViewLinkingAppleCore`.
public func validateDeepLinkUrl(_ raw: String) -> Result<String, UrlValidationError> {
    if let trimmed = validateLinkingUrl(raw) {
        return .success(trimmed)
    }
    return validateOutgoingLinkingUrl(raw, denyBlockedSchemes: false)
}

/// Validates an outgoing URL via `NativeViewLinkingAppleCore`, enforcing HTTP(S) authority and blocked-scheme rules.
public func validateOutgoingUrl(
    _ raw: String,
    denyBlockedSchemes: Bool = true
) -> Result<String, UrlValidationError> {
    validateOutgoingLinkingUrl(raw, denyBlockedSchemes: denyBlockedSchemes)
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
