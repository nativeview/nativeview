import Foundation
import NveHost
#if canImport(CoreGraphics)
import CoreGraphics
#endif

/// Cross-platform widget presentation family matching Rust `nve_widgets::WidgetFamily`.
public enum NveWidgetFamily: UInt8, Hashable, Sendable, CaseIterable {
    case systemSmall = 0
    case systemMedium = 1
    case systemLarge = 2
    case systemExtraLarge = 3
    case accessoryCircular = 4
    case accessoryRectangular = 5
    case accessoryInline = 6
    case liveActivityLockScreen = 7
    case liveActivityDynamicIslandCompact = 8
    case liveActivityDynamicIslandExpanded = 9
    case liveActivityDynamicIslandMinimal = 10

    /// `true` on families where WidgetKit ignores inner `Link` views and requires root `.widgetURL(_:)`.
    public var hoistsLinkToWidgetURL: Bool {
        switch self {
        case .systemSmall, .accessoryCircular, .accessoryRectangular, .accessoryInline:
            return true
        case .systemMedium, .systemLarge, .systemExtraLarge,
             .liveActivityLockScreen, .liveActivityDynamicIslandCompact,
             .liveActivityDynamicIslandExpanded, .liveActivityDynamicIslandMinimal:
            return false
        }
    }

    /// `true` for the Lock Screen / watchOS single-line inline family.
    public var isAccessoryInline: Bool { self == .accessoryInline }

    /// `true` for Lock Screen / watchOS accessory families.
    public var isAccessory: Bool {
        switch self {
        case .accessoryCircular, .accessoryRectangular, .accessoryInline:
            return true
        default:
            return false
        }
    }

    /// Reference bounding point size for WidgetKit family downsampling caps.
    public var defaultSizePt: CGSize {
        switch self {
        case .systemSmall: return CGSize(width: 170, height: 170)
        case .systemMedium: return CGSize(width: 364, height: 170)
        case .systemLarge: return CGSize(width: 364, height: 382)
        case .systemExtraLarge: return CGSize(width: 760, height: 382)
        case .accessoryCircular: return CGSize(width: 76, height: 76)
        case .accessoryRectangular: return CGSize(width: 172, height: 76)
        case .accessoryInline: return CGSize(width: 240, height: 26)
        case .liveActivityLockScreen, .liveActivityDynamicIslandExpanded:
            return CGSize(width: 364, height: 160)
        case .liveActivityDynamicIslandCompact:
            return CGSize(width: 200, height: 40)
        case .liveActivityDynamicIslandMinimal:
            return CGSize(width: 40, height: 40)
        }
    }
}

/// `nve.widget.style` (`WidgetStyle::style_flags`) bit constants matching Rust `nve_widgets::tables`.
public enum NveWidgetStyleFlags {
    public static let accentable: UInt32 = 1 << 0
    public static let privacySensitive: UInt32 = 1 << 1
    public static let containerRelativeShape: UInt32 = 1 << 2
}

/// `nve.widget.action` (`WidgetAction::action_flags`) bit constants matching Rust `nve_widgets::tables`.
public enum NveWidgetActionFlags {
    public static let takesToggleBool: UInt32 = 1 << 0
    public static let opensApp: UInt32 = 1 << 1
}

/// Runtime status codes matching `NveRuntimeStatus` (`nve_runtime_abi.generated.h`).
public enum NveWidgetRuntimeStatus: Int32, Error, Equatable, Sendable {
    case ok = 0
    case invalidArg = 1
    case unsupported = 2
    case busy = 3
    case io = 4
    case panic = 5
    case notFound = 6
    case error = 7

    public static func fromRaw(_ raw: Int32) -> NveWidgetRuntimeStatus {
        NveWidgetRuntimeStatus(rawValue: raw) ?? .error
    }
}

/// Monotonic 16-byte Hybrid Logical Clock operation identifier matching Rust `nve_widgets::OpId`.
public struct NveWidgetOpId: Hashable, Sendable {
    public var hlcNs: UInt64
    public var logicalSeq: UInt32
    public var writerNonce: UInt32

    public static let zero = NveWidgetOpId(hlcNs: 0, logicalSeq: 0, writerNonce: 0)

    public init(hlcNs: UInt64, logicalSeq: UInt32, writerNonce: UInt32) {
        self.hlcNs = hlcNs
        self.logicalSeq = logicalSeq
        self.writerNonce = writerNonce
    }

    public func encodeWire(into w: inout WireWriter) {
        w.putU64(hlcNs)
        w.putU32(logicalSeq)
        w.putU32(writerNonce)
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetOpId {
        let hlcNs = try r.readU64()
        let logicalSeq = try r.readU32()
        let writerNonce = try r.readU32()
        return NveWidgetOpId(hlcNs: hlcNs, logicalSeq: logicalSeq, writerNonce: writerNonce)
    }
}

/// Schedule hint matching Rust `nve_widgets::WidgetReloadPolicy`.
public enum NveWidgetReloadPolicy: Equatable, Sendable {
    case atEnd
    case afterEpochS(Int64)
    case never

    public func encodeWire(into w: inout WireWriter) {
        switch self {
        case .atEnd:
            w.putU8(0)
        case .afterEpochS(let epochS):
            w.putU8(1)
            w.putI64(epochS)
        case .never:
            w.putU8(2)
        }
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetReloadPolicy {
        let tag = try r.readU8()
        switch tag {
        case 0: return .atEnd
        case 1: return .afterEpochS(try r.readI64())
        case 2: return .never
        default: throw .invalidEnum("WidgetReloadPolicy", Int64(tag))
        }
    }
}

/// Scheduled timeline entry metadata matching Rust `nve_widgets::WidgetTimelineEntry`.
public struct NveWidgetTimelineEntryMeta: Equatable, Sendable {
    public var effectiveEpochS: Int64
    public var relevanceScore: Float
    public var stateBytes: [UInt8]

    public init(effectiveEpochS: Int64, relevanceScore: Float = 0, stateBytes: [UInt8] = []) {
        self.effectiveEpochS = effectiveEpochS
        self.relevanceScore = relevanceScore
        self.stateBytes = stateBytes
    }

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        w.putI64(effectiveEpochS)
        w.putF32(relevanceScore)
        try w.putBytes(stateBytes)
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetTimelineEntryMeta {
        let epochS = try r.readI64()
        let score = try r.readF32()
        let state = try r.readBytes()
        return NveWidgetTimelineEntryMeta(effectiveEpochS: epochS, relevanceScore: score, stateBytes: state)
    }
}

/// Complete timeline metadata matching Rust `nve_widgets::WidgetTimelineMeta`.
public struct NveWidgetTimelineMeta: Equatable, Sendable {
    public var entries: [NveWidgetTimelineEntryMeta]
    public var reloadPolicy: NveWidgetReloadPolicy

    public init(entries: [NveWidgetTimelineEntryMeta] = [], reloadPolicy: NveWidgetReloadPolicy = .atEnd) {
        self.entries = entries
        self.reloadPolicy = reloadPolicy
    }

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        guard entries.count <= Int(wireDefaultMaxItems) else { throw .lenOverflow }
        try w.putLen(entries.count)
        for entry in entries {
            try entry.encodeWire(into: &w)
        }
        reloadPolicy.encodeWire(into: &w)
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetTimelineMeta {
        try r.enterDepth()
        defer { r.leaveDepth() }
        let count = try r.readU32()
        guard count <= wireDefaultMaxItems else { throw .lenOverflow }
        var entries: [NveWidgetTimelineEntryMeta] = []
        entries.reserveCapacity(Int(min(count, 64)))
        for _ in 0..<count {
            entries.append(try NveWidgetTimelineEntryMeta.decodeWire(from: &r))
        }
        let policy = try NveWidgetReloadPolicy.decodeWire(from: &r)
        return NveWidgetTimelineMeta(entries: entries, reloadPolicy: policy)
    }
}

/// Selectable v1 entity configuration option matching Rust `nve_widgets::WidgetConfigOption`.
public struct NveWidgetConfigOption: Hashable, Sendable {
    public var id: String
    public var title: String
    public var subtitle: String?

    public init(id: String, title: String, subtitle: String? = nil) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
    }

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        try w.putStr(id)
        try w.putStr(title)
        if let subtitle {
            w.putBool(true)
            try w.putStr(subtitle)
        } else {
            w.putBool(false)
        }
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetConfigOption {
        let id = try r.readStr()
        let title = try r.readStr()
        try r.enterDepth()
        defer { r.leaveDepth() }
        let subtitle: String? = try r.readBool() ? try r.readStr() : nil
        return NveWidgetConfigOption(id: id, title: title, subtitle: subtitle)
    }

    public static func encodeListWire(_ options: [NveWidgetConfigOption], into w: inout WireWriter) throws(WireCodecError) {
        guard options.count <= Int(wireDefaultMaxItems) else { throw .lenOverflow }
        try w.putLen(options.count)
        for opt in options {
            try opt.encodeWire(into: &w)
        }
    }

    public static func decodeListWire(from r: inout WireReader) throws(WireCodecError) -> [NveWidgetConfigOption] {
        try r.enterDepth()
        defer { r.leaveDepth() }
        let count = try r.readU32()
        guard count <= wireDefaultMaxItems else { throw .lenOverflow }
        var out: [NveWidgetConfigOption] = []
        out.reserveCapacity(Int(min(count, 64)))
        for _ in 0..<count {
            out.append(try NveWidgetConfigOption.decodeWire(from: &r))
        }
        return out
    }
}

/// Binary action request matching Rust `nve_widgets::WidgetActionRequest`.
public struct NveWidgetActionRequest: Equatable, Sendable {
    public var actionId: UInt64
    public var schemaHash: UInt64
    public var payload: [UInt8]
    public var toggleValue: Bool?
    public var nowNs: UInt64

    public init(
        actionId: UInt64,
        schemaHash: UInt64,
        payload: [UInt8] = [],
        toggleValue: Bool? = nil,
        nowNs: UInt64 = 0
    ) {
        self.actionId = actionId
        self.schemaHash = schemaHash
        self.payload = payload
        self.toggleValue = toggleValue
        self.nowNs = nowNs
    }

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        w.putU64(actionId)
        w.putU64(schemaHash)
        try w.putBytes(payload)
        if let toggleValue {
            w.putBool(true)
            w.putBool(toggleValue)
        } else {
            w.putBool(false)
        }
        w.putU64(nowNs)
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetActionRequest {
        let actionId = try r.readU64()
        let schemaHash = try r.readU64()
        let payload = try r.readBytes()
        try r.enterDepth()
        let toggleValue: Bool? = try r.readBool() ? try r.readBool() : nil
        r.leaveDepth()
        let nowNs = try r.readU64()
        return NveWidgetActionRequest(
            actionId: actionId,
            schemaHash: schemaHash,
            payload: payload,
            toggleValue: toggleValue,
            nowNs: nowNs
        )
    }
}

/// Categorized HTTP transport error matching Rust `nve_widgets::HttpCompletionErrorKind`.
public enum NveHttpCompletionErrorKind: UInt8, Hashable, Sendable {
    case none = 0
    case network = 1
    case timeout = 2
    case auth = 3
    case cancelled = 4
    case other = 5
}

/// Binary HTTP completion payload matching Rust `nve_widgets::HttpActionCompletion`.
public struct NveHttpActionCompletion: Equatable, Sendable {
    public var opId: NveWidgetOpId
    public var reloadKind: String
    public var httpStatus: UInt16
    public var errKind: NveHttpCompletionErrorKind
    public var body: [UInt8]

    public init(
        opId: NveWidgetOpId,
        reloadKind: String,
        httpStatus: UInt16,
        errKind: NveHttpCompletionErrorKind,
        body: [UInt8] = []
    ) {
        self.opId = opId
        self.reloadKind = reloadKind
        self.httpStatus = httpStatus
        self.errKind = errKind
        self.body = body
    }

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        opId.encodeWire(into: &w)
        try w.putStr(reloadKind)
        w.putU16(httpStatus)
        w.putU8(errKind.rawValue)
        try w.putBytes(body)
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveHttpActionCompletion {
        let opId = try NveWidgetOpId.decodeWire(from: &r)
        let reloadKind = try r.readStr()
        let httpStatus = try r.readU16()
        let rawErr = try r.readU8()
        guard let errKind = NveHttpCompletionErrorKind(rawValue: rawErr) else {
            throw .invalidEnum("HttpCompletionErrorKind", Int64(rawErr))
        }
        let body = try r.readBytes()
        return NveHttpActionCompletion(
            opId: opId,
            reloadKind: reloadKind,
            httpStatus: httpStatus,
            errKind: errKind,
            body: body
        )
    }
}

/// Action dispatch outcome matching Rust `nve_widgets::WidgetActionResult`.
public enum NveWidgetActionResult: Equatable, Sendable {
    case completed(reloadKind: String?)
    case schemaMismatch(reloadKind: String?)
    case performHttp(
        opId: NveWidgetOpId,
        reloadKind: String,
        method: String,
        path: String,
        contentType: String,
        body: [UInt8],
        reloadOptimistic: Bool
    )
    case openApp(route: String)

    public func encodeWire(into w: inout WireWriter) throws(WireCodecError) {
        switch self {
        case .completed(let reloadKind):
            w.putU8(0)
            try Self.encodeOptionalString(reloadKind, into: &w)
        case .schemaMismatch(let reloadKind):
            w.putU8(1)
            try Self.encodeOptionalString(reloadKind, into: &w)
        case let .performHttp(opId, reloadKind, method, path, contentType, body, reloadOptimistic):
            w.putU8(2)
            opId.encodeWire(into: &w)
            try w.putStr(reloadKind)
            try w.putStr(method)
            try w.putStr(path)
            try w.putStr(contentType)
            try w.putBytes(body)
            w.putBool(reloadOptimistic)
        case .openApp(let route):
            w.putU8(3)
            try w.putStr(route)
        }
    }

    public static func decodeWire(from r: inout WireReader) throws(WireCodecError) -> NveWidgetActionResult {
        let tag = try r.readU8()
        switch tag {
        case 0:
            return .completed(reloadKind: try decodeOptionalString(from: &r))
        case 1:
            return .schemaMismatch(reloadKind: try decodeOptionalString(from: &r))
        case 2:
            let opId = try NveWidgetOpId.decodeWire(from: &r)
            let reloadKind = try r.readStr()
            let method = try r.readStr()
            let path = try r.readStr()
            let contentType = try r.readStr()
            let body = try r.readBytes()
            let reloadOptimistic = try r.readBool()
            return .performHttp(
                opId: opId,
                reloadKind: reloadKind,
                method: method,
                path: path,
                contentType: contentType,
                body: body,
                reloadOptimistic: reloadOptimistic
            )
        case 3:
            return .openApp(route: try r.readStr())
        default:
            throw .invalidEnum("WidgetActionResult", Int64(tag))
        }
    }

    private static func encodeOptionalString(_ value: String?, into w: inout WireWriter) throws(WireCodecError) {
        if let value {
            w.putBool(true)
            try w.putStr(value)
        } else {
            w.putBool(false)
        }
    }

    private static func decodeOptionalString(from r: inout WireReader) throws(WireCodecError) -> String? {
        try r.enterDepth()
        defer { r.leaveDepth() }
        return try r.readBool() ? try r.readStr() : nil
    }
}

/// Canonical length-prefixed flat resource codec matching Rust `nve_widgets::WidgetActionPayload`.
///
/// Layout: `[byte_len: u32 LE, payload_bytes..., zero_pad_to_4]`, rejecting `byte_len > 4096`
/// or non-zero trailing pad bytes.
public enum NveWidgetActionPayloadCodec {
    public static let maxPayloadBytes = 4_096

    /// Validates header, alignment, and trailing zero padding without copying, returning the
    /// borrowed payload sub-slice.
    public static func validateCanonicalSlice(_ raw: UnsafeRawBufferPointer) -> UnsafeRawBufferPointer? {
        guard raw.count >= 4, raw.count % 4 == 0 else { return nil }
        let byteLen = Int(UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 0, as: UInt32.self)))
        guard byteLen <= maxPayloadBytes else { return nil }
        let padded = ((byteLen + 3) / 4) * 4
        guard raw.count == 4 + padded else { return nil }
        for i in (4 + byteLen)..<raw.count {
            if raw[i] != 0 { return nil }
        }
        return UnsafeRawBufferPointer(rebasing: raw[4..<(4 + byteLen)])
    }

    public static func decodeCanonicalBytes(_ raw: UnsafeRawBufferPointer) -> [UInt8]? {
        guard let slice = validateCanonicalSlice(raw) else { return nil }
        if slice.isEmpty { return [] }
        return Array(slice)
    }

    /// Validates and Base64-encodes a borrowed canonical payload directly with zero intermediate
    /// `[UInt8]` / `Data` heap copies.
    public static func decodeCanonicalBase64(_ raw: UnsafeRawBufferPointer) -> String? {
        guard let slice = validateCanonicalSlice(raw) else { return nil }
        guard let base = slice.baseAddress, !slice.isEmpty else { return "" }
        let view = Data(
            bytesNoCopy: UnsafeMutableRawPointer(mutating: base),
            count: slice.count,
            deallocator: .none
        )
        return view.base64EncodedString()
    }

    public static func encodeCanonicalBytes(_ payload: [UInt8]) -> [UInt8]? {
        guard payload.count <= maxPayloadBytes else { return nil }
        let padded = ((payload.count + 3) / 4) * 4
        var out = [UInt8](repeating: 0, count: 4 + padded)
        let len = UInt32(payload.count).littleEndian
        withUnsafeBytes(of: len) { src in
            for i in 0..<4 { out[i] = src[i] }
        }
        for i in 0..<payload.count {
            out[4 + i] = payload[i]
        }
        return out
    }
}

/// Decoder for core `nve.res.image_src` (`[tag: u32 LE, byte_len: u32 LE, utf8_padded_to_4...]`).
///
/// Widgets strictly accept tag `0` (URL/file path/asset identifier) and reject tag `1`
/// (inline raw encoded raster bytes) as well as inline `data:` URIs.
public enum NveImageSrcDecoder {
    public static let maxStringBytes = 256 * 1024

    public static func decodeUrl(_ raw: UnsafeRawBufferPointer) -> String? {
        guard raw.count >= 8, raw.count % 4 == 0 else { return nil }
        let tag = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 0, as: UInt32.self))
        guard tag == 0 else { return nil }
        let byteLen = Int(UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 4, as: UInt32.self)))
        guard byteLen <= maxStringBytes else { return nil }
        let padded = ((byteLen + 3) / 4) * 4
        guard raw.count == 8 + padded else { return nil }
        for i in (8 + byteLen)..<raw.count {
            if raw[i] != 0 { return nil }
        }
        let slice = UnsafeRawBufferPointer(rebasing: raw[8..<(8 + byteLen)])
        guard Utf8.isValid(slice) else { return nil }
        let url = String(decoding: slice, as: UTF8.self)
        if url.prefix(5).lowercased() == "data:" {
            return nil
        }
        return url
    }
}
