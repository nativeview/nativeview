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

    private struct FrameCacheKey: Hashable {
        let presetRaw: UInt32
        let sourceHash: UInt64
        let uniformsHash: UInt64
        let timeBits: UInt32
        let pixelW: Int
        let pixelH: Int
    }

    private struct CachedFrame {
        let image: CGImage
        var stamp: UInt64
    }

    private struct NodeAnimClock {
        var baseTimeBits: UInt32
        var baseTimeS: Float
        var accumulatedS: Double
        var startedAt: CFAbsoluteTime?
    }

    private let maxCachedFrames: Int
    private let lock = NSLock()
    private var frameCache: [FrameCacheKey: CachedFrame] = [:]
    private var nodeClocks: [NodeId: NodeAnimClock] = [:]
    private var lruClock: UInt64 = 0
    internal private(set) var frameRenderCountForTesting: Int = 0
    internal private(set) var frameCacheHitCountForTesting: Int = 0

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

    public func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        _ = (tables, nodeIndex)
        let raw = table.u32(rowIndex, NvShaderTables.Shader.shaderFlags) ?? NvShaderFlags.defaultRawValue
        return NvShaderFlags(rawValue: raw).isRunning
    }

    public func onMemoryPressure(_ level: NvMemoryPressureLevel) {
        renderer.trimMemory(level)
        lock.lock()
        defer { lock.unlock() }
        if level == NV_MEMORY_PRESSURE_MODERATE {
            let target = frameCache.count / 2
            while frameCache.count > target,
                  let victim = frameCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                frameCache.removeValue(forKey: victim)
            }
        } else {
            frameCache.removeAll(keepingCapacity: false)
            nodeClocks.removeAll(keepingCapacity: false)
        }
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
        if preset == .custom {
            guard sourceId != 0,
                  let srcBytes = store.flatResource(sourceId, kind: NvShaderTables.Shader.sourceResourceKind, in: scene)
            else { return }
            let decoded: (msl: String, hash: UInt64)? = srcBytes.withUnsafeBytes { raw in
                guard let view = NvShaderSourceView(bytes: raw), let msl = view.msl else { return nil }
                return (msl, view.contentHash)
            }
            guard let decoded else { return }
            customMsl = decoded.msl
            sourceHash = decoded.hash
        }

        let uniformBytes: [UInt8]? = uniformsId != 0
            ? store.flatResource(uniformsId, kind: NvShaderTables.Shader.uniformsResourceKind, in: scene)
            : nil

        let scale = paintContext.displayScale > 0 && paintContext.displayScale.isFinite ? paintContext.displayScale : 1
        let pixelW = max(1, min(NvShaderMetalRenderer.maxRenderDimension, Int((rect.width * scale).rounded())))
        let pixelH = max(1, min(NvShaderMetalRenderer.maxRenderDimension, Int((rect.height * scale).rounded())))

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
        let key = FrameCacheKey(
            presetRaw: preset.rawValue,
            sourceHash: sourceHash,
            uniformsHash: uniforms?.contentHash ?? 0,
            timeBits: timeS.bitPattern,
            pixelW: pixelW,
            pixelH: pixelH
        )

        lock.lock()
        if var hit = frameCache[key] {
            lruClock &+= 1
            hit.stamp = lruClock
            frameCache[key] = hit
            frameCacheHitCountForTesting += 1
            lock.unlock()
            return hit.image
        }
        lock.unlock()

        guard let cgImage = renderer.renderCGImage(
            preset: preset,
            customMsl: customMsl,
            uniforms: uniforms,
            width: pixelW,
            height: pixelH,
            timeS: timeS,
            displayScale: displayScale
        ) else {
            return nil
        }

        lock.lock()
        frameRenderCountForTesting += 1
        lruClock &+= 1
        if frameCache.count >= maxCachedFrames, frameCache[key] == nil,
           let victim = frameCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
        {
            frameCache.removeValue(forKey: victim)
        }
        frameCache[key] = CachedFrame(image: cgImage, stamp: lruClock)
        lock.unlock()
        return cgImage
    }

    private func resolveTimeS(nodeId: NodeId, rowTimeS: Float, flags: NvShaderFlags) -> Float {
        let base = NvShaderUniformValue.sanitizeFloat(rowTimeS)
        guard flags.animate else {
            lock.lock()
            nodeClocks.removeValue(forKey: nodeId)
            lock.unlock()
            return base
        }

        let now = CFAbsoluteTimeGetCurrent()
        let baseBits = base.bitPattern
        lock.lock()
        defer { lock.unlock() }

        if nodeClocks.count >= Self.maxTrackedNodeClocks, nodeClocks[nodeId] == nil {
            nodeClocks.removeAll(keepingCapacity: true)
        }

        var clock = nodeClocks[nodeId] ?? NodeAnimClock(
            baseTimeBits: baseBits,
            baseTimeS: base,
            accumulatedS: 0,
            startedAt: flags.paused ? nil : now
        )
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
