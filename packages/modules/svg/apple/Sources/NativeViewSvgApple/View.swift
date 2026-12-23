#if canImport(SwiftUI)
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSvgAppleCore
import NativeViewSvgDirect
import SwiftUI

#if os(macOS)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif

/// How `NvSvg` inscribes the picture's `viewBox` into its layout bounds.
public enum NvSvgFit: Hashable, Sendable {
    case contain
    case cover
    case fill
}

/// Thread-safe bounded cache mapping `<svg>` XML markup strings to compiled `nv.res.svg_picture`
/// bytes so SwiftUI re-renders never re-parse unchanged markup.
public final class NvSvgPictureCache: @unchecked Sendable {
    public static let shared = NvSvgPictureCache()

    private let lock = NSLock()
    private let maxEntries: Int
    private var entries: [String: Data] = [:]
    private var insertionOrder: [String] = []

    public init(maxEntries: Int = 64) {
        self.maxEntries = max(1, maxEntries)
    }

    /// Number of currently cached compiled pictures.
    public var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return entries.count
    }

    /// Returns cached compiled `nv.res.svg_picture` bytes for `markup`, compiling once via
    /// `SvgClient` on cache miss. Returns `nil` if compilation fails (failures are not cached).
    public func pictureData(forMarkup markup: String, client: SvgClient? = nil) -> Data? {
        guard !markup.isEmpty else { return nil }
        lock.lock()
        if let cached = entries[markup] {
            lock.unlock()
            return cached
        }
        lock.unlock()

        let resolvedClient = client ?? SvgClient()
        guard let bytes = try? resolvedClient.parseMarkup(markup), !bytes.isEmpty else {
            return nil
        }
        let data = Data(bytes)

        lock.lock()
        if entries[markup] == nil {
            if insertionOrder.count >= maxEntries, let evicted = insertionOrder.first {
                insertionOrder.removeFirst()
                entries.removeValue(forKey: evicted)
            }
            insertionOrder.append(markup)
            entries[markup] = data
        }
        let result = entries[markup] ?? data
        lock.unlock()
        return result
    }

    /// Removes all cached entries.
    public func clear() {
        lock.lock()
        entries.removeAll(keepingCapacity: false)
        insertionOrder.removeAll(keepingCapacity: false)
        lock.unlock()
    }
}

/// Standalone SwiftUI `View` rendering a validated flat `nv.res.svg_picture` buffer (or `<svg>` XML
/// markup compiled once via `SvgClient` and cached) via CoreGraphics + CoreImage
/// (`NativeViewSvgAppleCore`).
public struct NvSvg: View {
    public let pictureData: Data?
    public let fit: NvSvgFit
    public let tint: Color?
    public let tintRgba: UInt32?
    public let opacity: Double
    public let mirrorDirectional: Bool

    @Environment(\.layoutDirection) private var layoutDirection

    /// Creates an SVG view from precompiled `nv.res.svg_picture` bytes (zero Rust/FFI dependency at
    /// render time).
    public init(
        pictureData: Data?,
        fit: NvSvgFit = .contain,
        tint: Color? = nil,
        tintRgba: UInt32? = nil,
        opacity: Double = 1.0,
        mirrorDirectional: Bool = false
    ) {
        self.pictureData = pictureData
        self.fit = fit
        self.tint = tint
        self.tintRgba = tintRgba
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.mirrorDirectional = mirrorDirectional
    }

    /// Creates an SVG view from `<svg>` XML markup, compiling once via `SvgClient` and caching the
    /// canonical `nv.res.svg_picture` bytes in `cache`.
    public init(
        markup: String,
        fit: NvSvgFit = .contain,
        tint: Color? = nil,
        tintRgba: UInt32? = nil,
        opacity: Double = 1.0,
        mirrorDirectional: Bool = false,
        cache: NvSvgPictureCache = .shared,
        client: SvgClient? = nil
    ) {
        self.init(
            pictureData: cache.pictureData(forMarkup: markup, client: client),
            fit: fit,
            tint: tint,
            tintRgba: tintRgba,
            opacity: opacity,
            mirrorDirectional: mirrorDirectional
        )
    }

    public var body: some View {
        let resolvedTint = tintRgba ?? tint.flatMap(Self.packColorRgba)
        let shouldMirror = mirrorDirectional && layoutDirection == .rightToLeft
        Canvas { context, size in
            guard let pictureData,
                  !pictureData.isEmpty,
                  size.width > 0,
                  size.height > 0,
                  opacity > 0
            else { return }
            pictureData.withUnsafeBytes { raw in
                guard NvSvgPicture.validate(raw) == nil, let base = raw.baseAddress else { return }
                let bytesPtr = base.assumingMemoryBound(to: UInt8.self)
                let bounds = CGRect(origin: .zero, size: size)
                context.withCGContext { cg in
                    cg.saveGState()
                    cg.clip(to: bounds)
                    switch fit {
                    case .contain:
                        _ = nv_apple_cg_svg_render_bytes(
                            cg, bounds, bytesPtr, raw.count,
                            resolvedTint != nil, resolvedTint ?? 0, shouldMirror
                        )
                    case .cover:
                        if let vb = Self.readViewBox(raw), vb.w > 1e-6, vb.h > 1e-6 {
                            let scale = max(size.width / CGFloat(vb.w), size.height / CGFloat(vb.h))
                            let drawW = CGFloat(vb.w) * scale
                            let drawH = CGFloat(vb.h) * scale
                            let drawRect = CGRect(
                                x: (size.width - drawW) * 0.5,
                                y: (size.height - drawH) * 0.5,
                                width: drawW,
                                height: drawH
                            )
                            _ = nv_apple_cg_svg_render_bytes(
                                cg, drawRect, bytesPtr, raw.count,
                                resolvedTint != nil, resolvedTint ?? 0, shouldMirror
                            )
                        }
                    case .fill:
                        if let vb = Self.readViewBox(raw), vb.w > 1e-6, vb.h > 1e-6 {
                            let sx = size.width / CGFloat(vb.w)
                            let sy = size.height / CGFloat(vb.h)
                            let u = min(sx, sy)
                            if u > 0 {
                                cg.scaleBy(x: sx / u, y: sy / u)
                                let drawRect = CGRect(
                                    x: 0,
                                    y: 0,
                                    width: CGFloat(vb.w) * u,
                                    height: CGFloat(vb.h) * u
                                )
                                _ = nv_apple_cg_svg_render_bytes(
                                    cg, drawRect, bytesPtr, raw.count,
                                    resolvedTint != nil, resolvedTint ?? 0, shouldMirror
                                )
                            }
                        }
                    }
                    cg.restoreGState()
                }
            }
        }
        .opacity(opacity)
    }

    private static func readViewBox(_ raw: UnsafeRawBufferPointer) -> (w: Float, h: Float)? {
        guard raw.count >= NvSvgPicture.headerSize else { return nil }
        let wBits = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 20, as: UInt32.self))
        let hBits = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 24, as: UInt32.self))
        let w = Float(bitPattern: wBits)
        let h = Float(bitPattern: hBits)
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return nil }
        return (w, h)
    }

    private static func packColorRgba(_ color: Color) -> UInt32? {
        #if os(macOS)
        guard let ns = NSColor(color).usingColorSpace(.sRGB) else { return nil }
        let r = UInt32(max(0, min(255, Int((ns.redComponent * 255.0).rounded()))))
        let g = UInt32(max(0, min(255, Int((ns.greenComponent * 255.0).rounded()))))
        let b = UInt32(max(0, min(255, Int((ns.blueComponent * 255.0).rounded()))))
        let a = UInt32(max(0, min(255, Int((ns.alphaComponent * 255.0).rounded()))))
        return r | (g << 8) | (b << 16) | (a << 24)
        #elseif canImport(UIKit)
        var rf: CGFloat = 0, gf: CGFloat = 0, bf: CGFloat = 0, af: CGFloat = 0
        guard UIColor(color).getRed(&rf, green: &gf, blue: &bf, alpha: &af) else { return nil }
        let r = UInt32(max(0, min(255, Int((rf * 255.0).rounded()))))
        let g = UInt32(max(0, min(255, Int((gf * 255.0).rounded()))))
        let b = UInt32(max(0, min(255, Int((bf * 255.0).rounded()))))
        let a = UInt32(max(0, min(255, Int((af * 255.0).rounded()))))
        return r | (g << 8) | (b << 16) | (a << 24)
        #else
        return nil
        #endif
    }
}
#endif
