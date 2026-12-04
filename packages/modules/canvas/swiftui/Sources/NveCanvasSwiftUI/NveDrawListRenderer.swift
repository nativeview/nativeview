import Foundation
import NveCanvasApple
import NveCanvasAppleCore
import NveHost
import SwiftUI

/// Fixed `FlatResource` (`nve.res.draw_list`) word-stream constants sourced from the generated
/// `NveCanvasApple.NveDrawList` decoder.
public enum NveDrawListConstants {
    public static let wordSize: Int = 4
    public static let headerSize: Int = NveDrawList.headerSize
    public static let maxOps: Int = Int(NveDrawList.maxDrawOps)
    public static let maxPolylinePoints: Int = Int(NveDrawList.maxPolylinePoints)
    public static let maxClipDepth: Int = Int(NveDrawList.maxClipDepth)
}

/// Decoded header of a flat `nve.res.draw_list` `u32`-word draw-list buffer.
public struct NveDrawListHeader: Equatable, Sendable {
    public let opCount: UInt32

    public init(opCount: UInt32) {
        self.opCount = opCount
    }
}

/// Zero-copy `FlatResource` (`nve.res.draw_list`) SwiftUI `GraphicsContext` renderer backed by
/// the shared `NveCanvasAppleCore` CoreGraphics draw-list core (`nve_apple_cg_draw_list_render_bytes`).
public enum NveDrawListRenderer {
    public static let opClear: UInt32 = NveDrawListOpcode.clear.rawValue
    public static let opFillRect: UInt32 = NveDrawListOpcode.fillRect.rawValue
    public static let opFillRoundedRect: UInt32 = NveDrawListOpcode.fillRoundedRect.rawValue
    public static let opFillCircle: UInt32 = NveDrawListOpcode.fillCircle.rawValue
    public static let opStrokeLine: UInt32 = NveDrawListOpcode.strokeLine.rawValue
    public static let opStrokePolyline: UInt32 = NveDrawListOpcode.strokePolyline.rawValue
    public static let opClipRect: UInt32 = NveDrawListOpcode.clipRect.rawValue
    public static let opRestoreClip: UInt32 = NveDrawListOpcode.restoreClip.rawValue

    /// Strictly validates a flat `nve.res.draw_list` little-endian `u32`-word stream zero-copy from `raw`.
    public static func validate(_ raw: UnsafeRawBufferPointer) throws -> NveDrawListHeader {
        if let err = NveDrawList.validate(raw) {
            throw err
        }
        return NveDrawListHeader(opCount: NveDrawList.opCount(of: raw))
    }

    /// Validates a flat `nve.res.draw_list` `Data` payload.
    public static func validate(_ data: Data) throws -> NveDrawListHeader {
        try data.withUnsafeBytes { raw in
            try validate(raw)
        }
    }

    /// Zero-copy validates and renders flat `nve.res.draw_list` word bytes onto a SwiftUI
    /// `GraphicsContext` within `bounds` via the shared CoreGraphics renderer.
    @discardableResult
    public static func draw(
        _ raw: UnsafeRawBufferPointer,
        into context: inout GraphicsContext,
        in bounds: CGRect,
        cornerRadius: CGFloat = 0
    ) throws -> Int {
        let header = try validate(raw)
        guard bounds.origin.x.isFinite, bounds.origin.y.isFinite,
              bounds.width.isFinite, bounds.height.isFinite,
              bounds.width > 0, bounds.height > 0,
              let base = raw.baseAddress
        else {
            return Int(header.opCount)
        }
        context.withCGContext { cg in
            _ = nve_apple_cg_draw_list_render_bytes(
                cg,
                bounds,
                cornerRadius,
                base.assumingMemoryBound(to: UInt8.self),
                raw.count
            )
        }
        return Int(header.opCount)
    }

    /// Convenience zero-copy overload for `UnsafeBufferPointer<UInt8>` (e.g. `SceneReader` slices).
    @discardableResult
    public static func draw(
        _ bytes: UnsafeBufferPointer<UInt8>,
        into context: inout GraphicsContext,
        in bounds: CGRect,
        cornerRadius: CGFloat = 0
    ) throws -> Int {
        try draw(UnsafeRawBufferPointer(bytes), into: &context, in: bounds, cornerRadius: cornerRadius)
    }

    /// Convenience overload for `Data`.
    @discardableResult
    public static func draw(
        _ data: Data,
        into context: inout GraphicsContext,
        in bounds: CGRect,
        cornerRadius: CGFloat = 0
    ) throws -> Int {
        try data.withUnsafeBytes { raw in
            try draw(raw, into: &context, in: bounds, cornerRadius: cornerRadius)
        }
    }
}
