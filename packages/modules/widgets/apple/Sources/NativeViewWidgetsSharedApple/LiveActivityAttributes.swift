import Foundation
import NativeViewHost

/// Shared validation & encoding utilities for Live Activity payloads across all Apple platforms.
///
/// Apple's APNs remote-update limit for Live Activities is 4,096 bytes. Enforcing a 2,400-byte raw
/// state cap guarantees 4/3x Base64 expansion stays at <= 3,200 bytes, leaving ~896 bytes for the
/// surrounding APNs `aps` / `attributes` / `alert` JSON envelope.
public enum NvLiveActivityPayload {
    /// Hard maximum raw domain `state_bytes` length (matching Rust `MAX_LIVE_ACTIVITY_STATE_BYTES`).
    public static let maxStateBytes: Int = 2_400

    /// Validates `stateBytes.count <= maxStateBytes` and encodes it as canonical Base64.
    public static func encodeStateB64(_ stateBytes: [UInt8]) throws(DirectError) -> String {
        guard stateBytes.count <= maxStateBytes else {
            throw .status(ModStatus.invalidArg.rawValue)
        }
        if stateBytes.isEmpty {
            return ""
        }
        return Data(stateBytes).base64EncodedString()
    }

    /// Decodes a Base64-encoded Live Activity state string, rejecting payloads over `maxStateBytes`.
    public static func decodeStateB64(_ stateB64: String) -> [UInt8]? {
        if stateB64.isEmpty {
            return []
        }
        guard let data = Data(base64Encoded: stateB64), data.count <= maxStateBytes else {
            return nil
        }
        return Array(data)
    }

    /// Formats a raw APNs device/push token as lowercase hexadecimal.
    public static func hexToken(_ data: Data) -> String {
        var out = String()
        out.reserveCapacity(data.count * 2)
        let hex: [Character] = Array("0123456789abcdef")
        for byte in data {
            out.append(hex[Int(byte >> 4)])
            out.append(hex[Int(byte & 0x0F)])
        }
        return out
    }
}

#if canImport(ActivityKit) && os(iOS)
import ActivityKit

/// Generic `ActivityAttributes` shared by both the Main App (`NativeViewWidgetsHostApple`) and
/// WidgetKit extension (`NativeViewWidgetsProviderApple`) as a single Swift type identity.
///
/// Supports multiple Live Activity kinds and iOS 17.2+ Push-to-Start with zero user-authored Swift
/// attribute structs.
public struct NvLiveActivityAttributes: ActivityAttributes, Sendable {
    public struct ContentState: Codable, Hashable, Sendable {
        public var rev: UInt64
        public var stateB64: String

        public init(rev: UInt64, stateB64: String) {
            self.rev = rev
            self.stateB64 = stateB64
        }
    }

    public var kind: String
    public var instanceId: String

    public init(kind: String, instanceId: String) {
        self.kind = kind
        self.instanceId = instanceId
    }
}
#endif
