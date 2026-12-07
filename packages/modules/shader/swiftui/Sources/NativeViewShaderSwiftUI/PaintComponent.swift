import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewShaderApple
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.shader` nodes via `NvShaderMetalRenderer`
/// (real Metal GPU fragment pipeline with automatic `NvShaderCpuReference` fallback).
public final class NvShaderSwiftUIPaintComponent: NvSwiftUIPaintComponent, @unchecked Sendable {
    public var tableKey: Key64 { NvShaderTables.Shader.key }
    public var phase: NvSwiftUIPaintPhase { .beforeBorders }

    public let renderer: NvShaderMetalRenderer

    private static let defaultMaxCachedFrames = 32
    private static let maxTrackedNodeClocks = 256
    private static let timeQuantizeHz: Double = 60.0
    private static let maxQuantizeBucket: Double = 1e15

    private struct FrameCacheKey: Hashable {
        let presetRaw: UInt32
        let sourceHash: UInt64
        let uniformsHash: UInt64
        let quantizedTime: Int64
        let pixelW: Int
        let pixelH: Int
        let displayScaleBits: UInt32
    }

    private struct CachedFrame {
        let image: CGImage
        var stamp: UInt64
    }

    private struct NodeAnimClock {
        var baseTimeBits: UInt32
        var baseTimeS: Float
        var accumulatedS: Double
        var startedAt: TimeInterval?
        var lastTouched: UInt64
    }

    private let maxCachedFrames: Int
    private let lock = NSLock()
    private var frameCache: [FrameCacheKey: CachedFrame] = [:]
    private var nodeClocks: [NodeId: NodeAnimClock] = [:]
    private var lruClock: UInt64 = 0
    private var trimGeneration: UInt64 = 0
    private var _frameRenderCountForTesting: Int = 0
    private var _frameCacheHitCountForTesting: Int = 0

    internal var frameRenderCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return _frameRenderCountForTesting
    }

    internal var frameCacheHitCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return _frameCacheHitCountForTesting
    }

    internal var trackedClockCountForTesting: Int {
        lock.lock()
        defer { lock.unlock() }
        return nodeClocks.count
    }

    public init(
        renderer: NvShaderMetalRenderer = .shared,
        maxCachedFrames: Int = 32
    ) {
        self.renderer = renderer
        self.maxCachedFrames = max(1, maxCachedFrames)
    }

    /// Number of currently cached rendered shader frames.
    public var cachedFrameCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return frameCache.count
    }

    /// Quantizes `timeS` into deterministic 60 Hz cache buckets matching `ShaderPaintState`.
    internal static func quantizeTimeS(_ timeS: Float) -> Int64 {
        let t = NvShaderUniformValue.sanitizeFloat(timeS)
        let scaled = min(max(Double(t) * timeQuantizeHz, -maxQuantizeBucket), maxQuantizeBucket)
        return Int64(scaled.rounded())
    }

    internal static func dequantizeTimeS(_ bucket: Int64) -> Float {
        NvShaderUniformValue.sanitizeFloat(Float(Double(bucket) / timeQuantizeHz))
    }

    /// Computes bounded integer raster dimensions `(w, h)` in `Double` preserving aspect ratio
    /// before `Int(...)` conversion (matching `ShaderPaintState::resolve_raster_dimensions`).
    internal static func resolveRasterDimensions(width: CGFloat, height: CGFloat, scale: CGFloat) -> (Int, Int) {
        let lw = Double(width)
        let lh = Double(height)
        guard lw.isFinite, lh.isFinite, lw > 0, lh > 0 else { return (0, 0) }
        let s = (scale.isFinite && scale > 0) ? min(max(Double(scale), 1.0), 4.0) : 1.0
        let maxDim = Double(NvShaderMetalRenderer.maxRenderDimension)
        var pw = ceil(lw * s)
        var ph = ceil(lh * s)
        if !pw.isFinite || !ph.isFinite {
            let maxL = max(lw, lh)
            pw = floor((lw / maxL) * maxDim)
            ph = floor((lh / maxL) * maxDim)
        } else if pw > maxDim || ph > maxDim {
            let ratio = maxDim / max(pw, ph)
            pw = floor(pw * ratio)
            ph = floor(ph * ratio)
        }
        let w = Int(min(max(pw, 1.0), maxDim))
        let h = Int(min(max(ph, 1.0), maxDim))
        return (w, h)
    }

    public func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        _ = (tables, nodeIndex)
        let raw = table.u32(rowIndex, NvShaderTables.Shader.shaderFlags) ?? NvShaderFlags.defaultRawValue
        return NvShaderFlags(rawValue: raw).isRunning
    }

    public func onMemoryPressure(_ level: NvMemoryPressureLevel) {
        renderer.trimMemory(level)
        lock.lock()
        defer { lock.unlock() }
        trimGeneration &+= 1
        if level == NV_MEMORY_PRESSURE_MODERATE {
            let target = frameCache.count / 2
            while frameCache.count > target,
                  let victim = frameCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                frameCache.removeValue(forKey: victim)
            }
        } else {
            frameCache.removeAll(keepingCapacity: false)
        }
        // Preserve live/paused `nodeClocks` across memory pressure so animation continuity is never reset.
    }

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let table = paintContext.table
        let row = paintContext.rowIndex
        let rect = paintContext.rect
        guard table.key == NvShaderTables.Shader.key,
              table.words >= NvShaderTables.Shader.words,
              rect.origin.x.isFinite, rect.origin.y.isFinite,
              rect.width.isFinite, rect.height.isFinite,
              rect.width > 0, rect.height > 0
        else { return }

        let presetRaw = table.enumValue(row, NvShaderTables.Shader.preset) ?? NvShaderPreset.meshGradient.rawValue
        let preset = NvShaderPreset(rawValue: presetRaw) ?? .meshGradient
        let sourceId = table.resource(row, NvShaderTables.Shader.source) ?? 0
        let uniformsId = table.resource(row, NvShaderTables.Shader.uniforms) ?? 0
        let rawTime = table.f32(row, NvShaderTables.Shader.timeS) ?? 0
        let flags = NvShaderFlags(rawValue: table.u32(row, NvShaderTables.Shader.shaderFlags) ?? NvShaderFlags.defaultRawValue)
        let timeS = resolveTimeS(nodeId: paintContext.nodeId, rowTimeS: rawTime, flags: flags)

        let store = paintContext.store
        let scene = paintContext.tables.scene

        var customMsl: String?
        var sourceHash: UInt64 = 0
        if preset == .custom, sourceId != 0,
           let srcBytes = store.flatResource(sourceId, kind: NvShaderTables.Shader.sourceResourceKind, in: scene)
        {
            let decoded: (msl: String, hash: UInt64)? = srcBytes.withUnsafeBytes { raw in
                guard let view = NvShaderSourceView(bytes: raw), let msl = view.msl else { return nil }
                return (msl, view.contentHash)
            }
            if let decoded {
                customMsl = decoded.msl
                sourceHash = decoded.hash
            }
        }

        let uniformBytes: [UInt8]? = uniformsId != 0
            ? store.flatResource(uniformsId, kind: NvShaderTables.Shader.uniformsResourceKind, in: scene)
            : nil

        let scale = paintContext.displayScale > 0 && paintContext.displayScale.isFinite ? paintContext.displayScale : 1
        let (pixelW, pixelH) = Self.resolveRasterDimensions(width: rect.width, height: rect.height, scale: scale)
        guard pixelW > 0, pixelH > 0 else { return }

        let rendered: CGImage?
        if let uBytes = uniformBytes {
            rendered = uBytes.withUnsafeBytes { raw in
                let view = NvShaderUniformsView(bytes: raw)
                return resolveOrRenderFrame(
                    preset: preset,
                    customMsl: customMsl,
                    sourceHash: sourceHash,
                    uniforms: view,
                    timeS: timeS,
                    pixelW: pixelW,
                    pixelH: pixelH,
                    displayScale: Float(scale)
                )
            }
        } else {
            rendered = resolveOrRenderFrame(
                preset: preset,
                customMsl: customMsl,
                sourceHash: sourceHash,
                uniforms: nil,
                timeS: timeS,
                pixelW: pixelW,
                pixelH: pixelH,
                displayScale: Float(scale)
            )
        }

        guard let cgImage = rendered else { return }
        let swiftImage = Image(decorative: cgImage, scale: scale)

        if flags.clipToBounds {
            let radius = paintContext.cornerRadius
            let cornerStyle: RoundedCornerStyle = paintContext.tables.cornerCurveContinuous(paintContext.nodeIndex)
                ? .continuous
                : .circular
            let clipPath = radius > 0
                ? Path(roundedRect: rect, cornerRadius: radius, style: cornerStyle)
                : Path(rect)
            var clipped = context
            clipped.clip(to: clipPath)
            clipped.draw(swiftImage, in: rect)
        } else {
            context.draw(swiftImage, in: rect)
        }
    }

    private func resolveOrRenderFrame(
        preset: NvShaderPreset,
        customMsl: String?,
        sourceHash: UInt64,
        uniforms: NvShaderUniformsView?,
        timeS: Float,
        pixelW: Int,
        pixelH: Int,
        displayScale: Float
    ) -> CGImage? {
        let quantizedTime = Self.quantizeTimeS(timeS)
        let scaleSanitized = NvShaderUniformValue.sanitizeFloat(displayScale > 0 ? displayScale : 1.0)
        let key = FrameCacheKey(
            presetRaw: preset.rawValue,
            sourceHash: sourceHash,
            uniformsHash: uniforms?.contentHash ?? 0,
            quantizedTime: quantizedTime,
            pixelW: pixelW,
            pixelH: pixelH,
            displayScaleBits: scaleSanitized.bitPattern
        )

        lock.lock()
        if var hit = frameCache[key] {
            lruClock &+= 1
            hit.stamp = lruClock
            frameCache[key] = hit
            _frameCacheHitCountForTesting += 1
            lock.unlock()
            return hit.image
        }
        let genAtStart = trimGeneration
        lock.unlock()

        guard let cgImage = renderer.renderCGImage(
            preset: preset,
            customMsl: customMsl,
            uniforms: uniforms,
            width: pixelW,
            height: pixelH,
            timeS: Self.dequantizeTimeS(quantizedTime),
            displayScale: scaleSanitized
        ) else {
            return nil
        }

        lock.lock()
        _frameRenderCountForTesting += 1
        // Fence against concurrent `onMemoryPressure`: never re-seed cache after a trim fired mid-render.
        if trimGeneration == genAtStart {
            lruClock &+= 1
            if frameCache.count >= maxCachedFrames, frameCache[key] == nil,
               let victim = frameCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                frameCache.removeValue(forKey: victim)
            }
            frameCache[key] = CachedFrame(image: cgImage, stamp: lruClock)
        }
        lock.unlock()
        return cgImage
    }

    internal func resolveTimeS(
        nodeId: NodeId,
        rowTimeS: Float,
        flags: NvShaderFlags,
        now: TimeInterval = ProcessInfo.processInfo.systemUptime
    ) -> Float {
        let base = NvShaderUniformValue.sanitizeFloat(rowTimeS)
        guard flags.animate else {
            lock.lock()
            nodeClocks.removeValue(forKey: nodeId)
            lock.unlock()
            return base
        }

        let baseBits = base.bitPattern
        lock.lock()
        defer { lock.unlock() }

        lruClock &+= 1
        if nodeClocks.count >= Self.maxTrackedNodeClocks, nodeClocks[nodeId] == nil,
           let victim = nodeClocks.min(by: { $0.value.lastTouched < $1.value.lastTouched })?.key
        {
            nodeClocks.removeValue(forKey: victim)
        }

        var clock = nodeClocks[nodeId] ?? NodeAnimClock(
            baseTimeBits: baseBits,
            baseTimeS: base,
            accumulatedS: 0,
            startedAt: flags.paused ? nil : now,
            lastTouched: lruClock
        )
        clock.lastTouched = lruClock
        if clock.baseTimeBits != baseBits {
            clock.baseTimeBits = baseBits
            clock.baseTimeS = base
            clock.accumulatedS = 0
            clock.startedAt = flags.paused ? nil : now
        }
        let resolved: Float
        if flags.paused {
            if let started = clock.startedAt {
                clock.accumulatedS += max(0, now - started)
                clock.startedAt = nil
            }
            resolved = NvShaderUniformValue.sanitizeFloat(clock.baseTimeS + Float(clock.accumulatedS))
        } else {
            let started = clock.startedAt ?? now
            clock.startedAt = started
            let elapsed = clock.accumulatedS + max(0, now - started)
            resolved = NvShaderUniformValue.sanitizeFloat(clock.baseTimeS + Float(elapsed))
        }
        nodeClocks[nodeId] = clock
        return resolved
    }
}
