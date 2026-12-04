import Foundation
import NativeViewCanvasApple
import NativeViewCanvasAppleCore
import NativeViewHost
import SwiftUI

/// Fixed `FlatResource` (`nv.res.draw_list`) word-stream constants sourced from the generated
/// `NativeViewCanvasApple.NvDrawList` decoder.
public enum NvDrawListConstants {
    public static let wordSize: Int = 4
    public static let headerSize: Int = NvDrawList.headerSize
    public static let maxOps: Int = Int(NvDrawList.maxDrawOps)
    public static let maxPolylinePoints: Int = Int(NvDrawList.maxPolylinePoints)
    public static let maxClipDepth: Int = Int(NvDrawList.maxClipDepth)
}

/// Decoded header of a flat `nv.res.draw_list` `u32`-word draw-list buffer.
public struct NvDrawListHeader: Equatable, Sendable {
    public let opCount: UInt32

    public init(opCount: UInt32) {
        self.opCount = opCount
    }
}

/// Zero-copy `FlatResource` (`nv.res.draw_list`) SwiftUI `GraphicsContext` renderer backed by
/// the shared `NativeViewCanvasAppleCore` CoreGraphics draw-list core (`nv_apple_cg_draw_list_render_bytes`).
public enum NvDrawListRenderer {
    public static let opClear: UInt32 = NvDrawListOpcode.clear.rawValue
    public static let opFillRect: UInt32 = NvDrawListOpcode.fillRect.rawValue
    public static let opFillRoundedRect: UInt32 = NvDrawListOpcode.fillRoundedRect.rawValue
    public static let opFillCircle: UInt32 = NvDrawListOpcode.fillCircle.rawValue
    public static let opStrokeLine: UInt32 = NvDrawListOpcode.strokeLine.rawValue
    public static let opStrokePolyline: UInt32 = NvDrawListOpcode.strokePolyline.rawValue
    public static let opClipRect: UInt32 = NvDrawListOpcode.clipRect.rawValue
    public static let opRestoreClip: UInt32 = NvDrawListOpcode.restoreClip.rawValue

    /// Strictly validates a flat `nv.res.draw_list` little-endian `u32`-word stream zero-copy from `raw`.
    public static func validate(_ raw: UnsafeRawBufferPointer) throws -> NvDrawListHeader {
        if let err = NvDrawList.validate(raw) {
            throw err
        }
        return NvDrawListHeader(opCount: NvDrawList.opCount(of: raw))
    }

    /// Validates a flat `nv.res.draw_list` `Data` payload.
    public static func validate(_ data: Data) throws -> NvDrawListHeader {
        try data.withUnsafeBytes { raw in
            try validate(raw)
        }
    }

    /// Zero-copy validates and renders flat `nv.res.draw_list` word bytes onto a SwiftUI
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
            _ = nv_apple_cg_draw_list_render_bytes(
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
