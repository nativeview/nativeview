import Foundation
import NativeViewHost

/// Wire codec for `nv.res.native_component_props` (`[u32 le byte_len, payload, 0-pad to 4 B]`),
/// matching Rust `NativeComponentProps::{write_words, validate, view}` byte-for-byte.
public enum NvNativeComponentPropsCodec {
    /// Resource kind key (`nv.res.native_component_props`).
    public static let resourceKind: Key64 = NvNativeComponentTables.NativeComponent.propsResourceKind

    /// Maximum accepted raw `NvBinValue` props payload size in bytes.
    public static let maxPropsBytes: Int = NvNativeComponentPolicy.nativeComponentMaxPropsBytes

    /// Wraps raw `NvBinValue` bytes into the 4-byte-aligned `FlatResource` wire layout.
    /// Returns `nil` when `raw.count > maxPropsBytes`.
    public static func encodeWords(_ raw: Data) -> [UInt8]? {
        guard raw.count <= maxPropsBytes else { return nil }
        let padded = (raw.count + 3) & ~3
        var out = [UInt8](repeating: 0, count: 4 + padded)
        let len = UInt32(raw.count)
        out[0] = UInt8(truncatingIfNeeded: len)
        out[1] = UInt8(truncatingIfNeeded: len >> 8)
        out[2] = UInt8(truncatingIfNeeded: len >> 16)
        out[3] = UInt8(truncatingIfNeeded: len >> 24)
        if !raw.isEmpty {
            raw.withUnsafeBytes { src in
                for i in 0 ..< raw.count {
                    out[4 + i] = src[i]
                }
            }
        }
        return out
    }

    /// Validates and unwraps a `FlatResource` props blob into raw `NvBinValue` bytes.
    /// Returns `nil` when truncated, misaligned, oversized, or containing non-zero trailing padding.
    public static func decodeWords(_ blob: [UInt8]) -> Data? {
        guard blob.count >= 4, (blob.count & 3) == 0 else { return nil }
        let len = Int(
            UInt32(blob[0])
                | (UInt32(blob[1]) << 8)
                | (UInt32(blob[2]) << 16)
                | (UInt32(blob[3]) << 24)
        )
        guard len <= maxPropsBytes else { return nil }
        let padded = (len + 3) & ~3
        guard blob.count == 4 + padded else { return nil }
        for i in (4 + len) ..< blob.count where blob[i] != 0 {
            return nil
        }
        return len == 0 ? Data() : Data(blob[4 ..< (4 + len)])
    }
}

/// Shared placeholder styling and diagnostic label derived from generated `NvNativeComponentPolicy`.
public enum NvNativeComponentPlaceholderStyle {
    /// Longest accepted UTF-8 component name in bytes.
    public static let maxNameBytes: Int = NvNativeComponentPolicy.nativeComponentMaxNameBytes

    /// Packed engine RGBA (`r | g << 8 | b << 16 | a << 24`) placeholder fill color.
    public static let fillRgba: UInt32 = UInt32(truncatingIfNeeded: NvNativeComponentPolicy.nativeComponentPlaceholderFillRgba)

    /// Packed engine RGBA (`r | g << 8 | b << 16 | a << 24`) placeholder border & label color.
    public static let strokeRgba: UInt32 = UInt32(truncatingIfNeeded: NvNativeComponentPolicy.nativeComponentPlaceholderStrokeRgba)

    /// Returns `name` bounded to `maxNameBytes` UTF-8 bytes (on a scalar boundary) for safe
    /// placeholder labels, diagnostics, and warned-name deduplication.
    public static func boundedName(for name: String) -> String {
        if name.isEmpty { return "" }
        if name.utf8.count <= maxNameBytes { return name }
        var out = ""
        var bytes = 0
        for scalar in name.unicodeScalars {
            let len = scalar.utf8.count
            if bytes + len > maxNameBytes { break }
            out.unicodeScalars.append(scalar)
            bytes += len
        }
        return out + "…"
    }

    /// Bounded deduplication key for warned-name tracking (collapses empty and oversized names so
    /// arbitrary invalid inputs cannot grow warning caches unboundedly).
    public static func warningKey(for name: String) -> String {
        let count = name.utf8.count
        if count == 0 { return "<empty>" }
        if count > maxNameBytes { return "<oversized:\(boundedName(for: name))>" }
        return name
    }

    /// Canonical placeholder label shown when no factory is registered for `name`.
    public static func label(for name: String) -> String {
        "Unregistered native component: \(boundedName(for: name))"
    }
}

/// Decoded `nv.native_component` row (`Sendable` value model for Apple & SwiftUI hosts).
public struct NvNativeComponentModel: Equatable, Sendable {
    public let component: String
    public let props: Data

    public init(component: String = "", props: Data = Data()) {
        self.component = component
        self.props = props
    }

    /// `true` when `component` is empty or exceeds `NvNativeComponentPolicy.nativeComponentMaxNameBytes`.
    public var isNameInvalidOrOversized: Bool {
        let count = component.utf8.count
        return count == 0 || count > NvNativeComponentPlaceholderStyle.maxNameBytes
    }

    /// Canonical placeholder text for this component name.
    public var placeholderLabel: String {
        NvNativeComponentPlaceholderStyle.label(for: component)
    }

    /// Decodes row `row` from a validated `nv.native_component` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?,
        resolveResource: (UInt32, Key64) -> [UInt8]?
    ) -> NvNativeComponentModel {
        let name = table.str(row, NvNativeComponentTables.NativeComponent.component)
            .flatMap(resolveText) ?? ""
        let propsId = table.resource(row, NvNativeComponentTables.NativeComponent.props) ?? 0
        let decodedProps: Data
        if propsId != 0,
           let rawWords = resolveResource(propsId, NvNativeComponentPropsCodec.resourceKind),
           let unwrapped = NvNativeComponentPropsCodec.decodeWords(rawWords)
        {
            decodedProps = unwrapped
        } else {
            decodedProps = Data()
        }
        return NvNativeComponentModel(component: name, props: decodedProps)
    }
}
