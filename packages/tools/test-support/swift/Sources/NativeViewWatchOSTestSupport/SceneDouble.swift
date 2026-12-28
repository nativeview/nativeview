import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS
import SwiftUI


/// Little-endian packs `[UInt32]` into `[UInt8]` (for flat resource payloads like chart specs, draw lists, SVG).
public func nvPackU32Words(_ words: [UInt32]) -> [UInt8] {
    var out: [UInt8] = []
    out.reserveCapacity(words.count * 4)
    for w in words {
        withUnsafeBytes(of: w.littleEndian) { out.append(contentsOf: $0) }
    }
    return out
}

/// Appends a length-prefixed, 4-byte-padded UTF-8 string to a `[UInt32]` op word stream.
public func nvEncodeStrWords(_ words: inout [UInt32], _ s: String) {
    let bytes = Array(s.utf8)
    words.append(UInt32(bytes.count))
    var i = 0
    while i < bytes.count {
        let b0 = UInt32(bytes[i])
        let b1 = i + 1 < bytes.count ? UInt32(bytes[i + 1]) : 0
        let b2 = i + 2 < bytes.count ? UInt32(bytes[i + 2]) : 0
        let b3 = i + 3 < bytes.count ? UInt32(bytes[i + 3]) : 0
        words.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
        i += 4
    }
}

/// Samples a single sRGB premultiplied RGBA8 pixel at `(x, y)` (top-left origin) from `image`.
public func nvPixelAt(_ image: CGImage, x: Int, y: Int) -> (UInt8, UInt8, UInt8, UInt8) {
    var px = [UInt8](repeating: 0, count: 4)
    let ctx = CGContext(
        data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(
        image,
        in: CGRect(
            x: -CGFloat(x), y: -CGFloat(image.height - 1 - y),
            width: CGFloat(image.width), height: CGFloat(image.height)
        )
    )
    return (px[0], px[1], px[2], px[3])
}

/// Counts sRGB RGBA8 pixels inside `rect` (or the entire image when `rect == nil`) matching `predicate`.
public func nvCountPixels(
    _ image: CGImage,
    in rect: CGRect? = nil,
    matching predicate: (UInt8, UInt8, UInt8, UInt8) -> Bool
) -> Int {
    let w = image.width, h = image.height
    var px = [UInt8](repeating: 0, count: w * h * 4)
    let ctx = CGContext(
        data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    )!
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
    let minX = rect.map { max(0, Int($0.minX)) } ?? 0
    let maxX = rect.map { min(w, Int($0.maxX)) } ?? w
    let minY = rect.map { max(0, Int($0.minY)) } ?? 0
    let maxY = rect.map { min(h, Int($0.maxY)) } ?? h
    var count = 0
    for y in minY..<maxY {
        for x in minX..<maxX {
            let i = (y * w + x) * 4
            if predicate(px[i], px[i + 1], px[i + 2], px[i + 3]) { count += 1 }
        }
    }
    return count
}

/// Renders `store` via `NvSceneRenderer.draw` into a `CGImage` at `scale` (default `1`).
@MainActor
public func nvRenderScene(_ store: NvSceneStore, width: CGFloat, height: CGFloat, scale: CGFloat = 1) -> CGImage? {
    let view = Canvas { ctx, _ in NvSceneRenderer.draw(store: store, into: &ctx, displayScale: scale) }
        .frame(width: width, height: height)
    let renderer = ImageRenderer(content: view)
    renderer.scale = scale
    return renderer.cgImage
}

/// What a table event says besides where and when: compare a sent record's `tableWords` with the
/// expected value.
public struct NvTableWords: Equatable {
    public let table: Key64
    public let event: UInt32
    public let words: [UInt32]
    public let flags: EventFlags
    public let bytesLen: UInt32

    public init(table: Key64, event: UInt32, p0: UInt32 = 0) {
        self.init(EventRecord(timestamp: 0, table: table, surface: 0, node: 0, event: event, p0: p0))
    }

    fileprivate init(_ r: EventRecord) {
        table = r.table
        event = r.event
        words = (0..<6).map(r.payloadU32)
        flags = r.flags
        bytesLen = r.bytesLen
    }
}

public extension EventRecord {
    var tableWords: NvTableWords { NvTableWords(self) }
}

/// Shared in-memory scene double for SwiftUI paint-component and pack tests: a `SceneSurface`
/// served by `SceneRuntime` that republishes on every acquire (tests edit the scene directly)
/// and records every dispatched batch.
public final class NvSwiftUISceneDouble: SceneSurface, @unchecked Sendable {
    public static let shared = NvSwiftUISceneDouble()
    public static var api: UnsafePointer<NvRuntimeApi> { SceneRuntime.api }

    public var dispatchedBatches: [[BatchEvent]] = []
    public var nextDispatchDisposition: UInt32?

    public func reset() {
        clearNodes()
        resources = [:]
        dirtyResources = []
        frameId = 1
        sceneEpoch = 1
        dispatchedBatches = []
        nextDispatchDisposition = nil
    }

    override public func needsPublish(_ current: PublishedScene) -> Bool { true }

    /// Records one dispatched batch (`dispatch_events` and `dispatch_events_ex`, which carries raw
    /// pointer samples).
    override public func dispatch(_ reader: EventBatchReader) -> Bool {
        dispatchedBatches.append(Array(EventBatchBuilder.copy(from: reader).events))
        return false
    }

    override public func dispatchEx(_ reader: EventBatchReader) -> (changed: Bool, disposition: UInt32) {
        let changed = dispatch(reader)
        let disp = nextDispatchDisposition ?? UInt32(changed ? NV_INPUT_DISPOSITION_CONSUMED : NV_INPUT_DISPOSITION_PASS_THROUGH)
        return (changed, disp)
    }

    public func makeController(
        surfaceId: UInt32 = 1,
        components: NvSwiftUIComponentRegistry = NvSwiftUIComponentRegistry()
    ) throws -> NvSurfaceController {
        try NvSurfaceController(scene: self, surfaceId: surfaceId, components: components)
    }
}
