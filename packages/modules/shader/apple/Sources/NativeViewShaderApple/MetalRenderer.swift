import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
#if canImport(Metal)
import Metal
#endif

/// Real Apple Metal GPU fragment shader renderer with bounded pipeline LRU (including negative
/// caching for broken MSL), reflection-driven uniform packing, offscreen texture pooling,
/// OS memory-pressure trimming, and automatic fallback to `NvShaderCpuReference`.
public final class NvShaderMetalRenderer: @unchecked Sendable {
    public static let shared = NvShaderMetalRenderer()
    public static let defaultMaxCachedPipelines = 64
    public static let defaultMaxPooledTextures = 8
    public static let maxPackedUniformBytes = 1024
    public static let maxRenderDimension = 2048

    private struct PipelineCacheKey: Hashable {
        let sourceHash: UInt64
        let presetRaw: UInt32
    }

    #if canImport(Metal)
    private struct CompiledPipeline {
        let source: String
        let pipelineState: any MTLRenderPipelineState
        let uniformBufferIndex: Int?
        let uniformSize: Int
        let slots: [NvMetalUniformPacker.Slot]
    }

    private enum PipelineEntryValue {
        case compiled(CompiledPipeline)
        case failed(source: String)

        var source: String {
            switch self {
            case let .compiled(p): return p.source
            case let .failed(s): return s
            }
        }
    }

    private struct PipelineCacheEntry {
        let value: PipelineEntryValue
        var stamp: UInt64
    }

    private struct TextureSizeKey: Hashable {
        let width: Int
        let height: Int
    }

    private let device: (any MTLDevice)?
    private let commandQueue: (any MTLCommandQueue)?
    private var pipelineCache: [PipelineCacheKey: PipelineCacheEntry] = [:]
    private var texturePool: [TextureSizeKey: [any MTLTexture]] = [:]
    private var pooledTextureCount: Int = 0
    #endif

    /// Snapshot of renderer cache and compilation statistics (for diagnostics & tests).
    public struct Stats: Equatable, Sendable {
        public let cachedPipelines: Int
        public let pooledTextures: Int
        public let compileAttempts: UInt64
        public let pipelineHits: UInt64
        public let negativeHits: UInt64
        public let gpuRenders: UInt64
        public let cpuFallbackRenders: UInt64
    }

    private let maxCachedPipelines: Int
    private let maxPooledTextures: Int
    private let forceCpuFallback: Bool
    private let lock = NSLock()
    private var lruClock: UInt64 = 0
    private var trimGeneration: UInt64 = 0
    private var compileAttempts: UInt64 = 0
    private var pipelineHits: UInt64 = 0
    private var negativeHits: UInt64 = 0
    private var gpuRenders: UInt64 = 0
    private var cpuFallbackRenders: UInt64 = 0

    public init(
        maxCachedPipelines: Int = defaultMaxCachedPipelines,
        maxPooledTextures: Int = defaultMaxPooledTextures,
        forceCpuFallback: Bool = false
    ) {
        self.maxCachedPipelines = max(1, maxCachedPipelines)
        self.maxPooledTextures = max(1, maxPooledTextures)
        self.forceCpuFallback = forceCpuFallback
        #if canImport(Metal)
        if !forceCpuFallback, let dev = MTLCreateSystemDefaultDevice(), let queue = dev.makeCommandQueue() {
            self.device = dev
            self.commandQueue = queue
        } else {
            self.device = nil
            self.commandQueue = nil
        }
        #endif
    }

    /// `true` when backed by a live Metal GPU device and command queue.
    public var isMetalAvailable: Bool {
        #if canImport(Metal)
        return device != nil && commandQueue != nil
        #else
        return false
        #endif
    }

    /// Current cache occupancy and render counters.
    public var stats: Stats {
        lock.lock()
        defer { lock.unlock() }
        #if canImport(Metal)
        let pipes = pipelineCache.count
        let tex = pooledTextureCount
        #else
        let pipes = 0
        let tex = 0
        #endif
        return Stats(
            cachedPipelines: pipes,
            pooledTextures: tex,
            compileAttempts: compileAttempts,
            pipelineHits: pipelineHits,
            negativeHits: negativeHits,
            gpuRenders: gpuRenders,
            cpuFallbackRenders: cpuFallbackRenders
        )
    }

    /// Responds to OS memory pressure (`NV_MEMORY_PRESSURE_*`).
    /// - Moderate: releases pooled offscreen textures and evicts the oldest half of cached pipelines.
    /// - Background / Critical: releases all pooled textures and clears all cached pipelines.
    public func trimMemory(_ level: NvMemoryPressureLevel) {
        lock.lock()
        defer { lock.unlock() }
        trimGeneration &+= 1
        #if canImport(Metal)
        texturePool.removeAll(keepingCapacity: false)
        pooledTextureCount = 0
        if level == NV_MEMORY_PRESSURE_MODERATE {
            let target = pipelineCache.count / 2
            while pipelineCache.count > target,
                  let victim = pipelineCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
            {
                pipelineCache.removeValue(forKey: victim)
            }
        } else {
            pipelineCache.removeAll(keepingCapacity: false)
        }
        #endif
    }

    /// Renders `preset` (or custom MSL from `customMsl`) into tightly packed sRGB RGBA8 bytes.
    public func renderRgbaBytes(
        preset: NvShaderPreset,
        customMsl: String? = nil,
        uniforms: NvShaderUniformsView? = nil,
        width: Int,
        height: Int,
        timeS: Float,
        displayScale: Float = 1.0
    ) -> Data? {
        guard width > 0, height > 0, width <= Self.maxRenderDimension, height <= Self.maxRenderDimension else {
            return nil
        }

        #if canImport(Metal)
        if let dev = device, let queue = commandQueue {
            let resolvedMsl: String? = preset.isBuiltin
                ? NvShaderMetalPresets.mslSource(for: preset)
                : customMsl
            guard let msl = resolvedMsl, !msl.isEmpty else {
                return nil
            }
            if let compiled = getOrCompilePipeline(device: dev, msl: msl, preset: preset) {
                if let gpuBytes = executeMetalRender(
                    device: dev,
                    queue: queue,
                    pipeline: compiled,
                    uniforms: uniforms,
                    width: width,
                    height: height,
                    timeS: timeS,
                    displayScale: displayScale
                ) {
                    lock.lock()
                    gpuRenders &+= 1
                    lock.unlock()
                    return gpuBytes
                }
            } else if !preset.isBuiltin {
                // Custom MSL failed compilation (negative-cached); do not silently paint wrong pixels.
                return nil
            }
            // Built-in preset unexpectedly failed GPU execution: fall through to CPU reference.
        }
        #endif

        lock.lock()
        cpuFallbackRenders &+= 1
        lock.unlock()
        var out = Data(count: width * height * 4)
        let ok = out.withUnsafeMutableBytes { buf in
            NvShaderCpuReference.renderPresetRgbaBuffer(
                preset: preset,
                width: width,
                height: height,
                timeS: timeS,
                uniforms: uniforms,
                into: buf
            )
        }
        return ok ? out : nil
    }

    /// Renders `preset` (or custom MSL) into an sRGB `CGImage`.
    public func renderCGImage(
        preset: NvShaderPreset,
        customMsl: String? = nil,
        uniforms: NvShaderUniformsView? = nil,
        width: Int,
        height: Int,
        timeS: Float,
        displayScale: Float = 1.0
    ) -> CGImage? {
        guard let bytes = renderRgbaBytes(
            preset: preset,
            customMsl: customMsl,
            uniforms: uniforms,
            width: width,
            height: height,
            timeS: timeS,
            displayScale: displayScale
        ) else { return nil }
        return NvShaderCpuReference.makeCGImage(rgbaBytes: bytes, width: width, height: height)
    }

    #if canImport(Metal)
    private func getOrCompilePipeline(
        device: any MTLDevice,
        msl: String,
        preset: NvShaderPreset
    ) -> CompiledPipeline? {
        let key = PipelineCacheKey(sourceHash: Xxh64.constId(msl), presetRaw: preset.rawValue)

        lock.lock()
        if var entry = pipelineCache[key], entry.value.source == msl {
            lruClock &+= 1
            entry.stamp = lruClock
            pipelineCache[key] = entry
            switch entry.value {
            case let .compiled(p):
                pipelineHits &+= 1
                lock.unlock()
                return p
            case .failed:
                negativeHits &+= 1
                lock.unlock()
                return nil
            }
        }
        let genAtStart = trimGeneration
        lock.unlock()

        // Compile outside the lock so concurrent callers are never blocked by Metal shader compilation.
        let compiled = compilePipeline(device: device, msl: msl, preset: preset)

        lock.lock()
        compileAttempts &+= 1
        defer { lock.unlock() }
        // If `trimMemory` fired during compilation, still return the compiled result without re-seeding stale cache.
        if trimGeneration != genAtStart {
            return compiled
        }
        if let existing = pipelineCache[key], existing.value.source == msl {
            if case let .compiled(p) = existing.value { return p }
            return nil
        }
        lruClock &+= 1
        if pipelineCache.count >= maxCachedPipelines,
           let victim = pipelineCache.min(by: { $0.value.stamp < $1.value.stamp })?.key
        {
            pipelineCache.removeValue(forKey: victim)
        }
        if let compiled {
            pipelineCache[key] = PipelineCacheEntry(value: .compiled(compiled), stamp: lruClock)
        } else {
            pipelineCache[key] = PipelineCacheEntry(value: .failed(source: msl), stamp: lruClock)
        }
        return compiled
    }

    private func compilePipeline(
        device: any MTLDevice,
        msl: String,
        preset: NvShaderPreset
    ) -> CompiledPipeline? {
        let prepared = NvShaderMetalPresets.prepareMslForPipeline(msl)
        let options = MTLCompileOptions()
        guard let library = try? device.makeLibrary(source: prepared.source, options: options) else {
            return nil
        }

        let vertexFn: (any MTLFunction)?
        if let preferred = prepared.preferredVertexName, let fn = library.makeFunction(name: preferred) {
            vertexFn = fn
        } else {
            vertexFn = library.functionNames
                .compactMap { library.makeFunction(name: $0) }
                .first { $0.functionType == .vertex }
        }

        let fragmentFn: (any MTLFunction)?
        if let preferred = prepared.preferredFragmentName, let fn = library.makeFunction(name: preferred) {
            fragmentFn = fn
        } else {
            fragmentFn = library.functionNames
                .compactMap { library.makeFunction(name: $0) }
                .first { $0.functionType == .fragment }
        }

        guard let vert = vertexFn, let frag = fragmentFn else { return nil }

        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vert
        desc.fragmentFunction = frag
        desc.colorAttachments[0].pixelFormat = .rgba8Unorm

        var reflection: MTLRenderPipelineReflection?
        guard let pso = try? device.makeRenderPipelineState(
            descriptor: desc,
            options: [.bindingInfo],
            reflection: &reflection
        ) else {
            return nil
        }

        let defaults = NvShaderMetalPresets.defaultUniforms(for: preset)
        var bufferIndex: Int?
        var uniformSize = 0
        var slots: [NvMetalUniformPacker.Slot] = []

        if let bindings = reflection?.fragmentBindings {
            for binding in bindings {
                guard binding.type == .buffer,
                      let buf = binding as? any MTLBufferBinding,
                      let structType = buf.bufferStructType
                else { continue }
                let size = buf.bufferDataSize
                guard size > 0, size <= Self.maxPackedUniformBytes else { return nil }
                bufferIndex = buf.index
                uniformSize = size
                for member in structType.members {
                    if let slot = NvMetalUniformPacker.reflectMember(member, defaults: defaults) {
                        slots.append(slot)
                    }
                }
                break
            }
        }

        return CompiledPipeline(
            source: msl,
            pipelineState: pso,
            uniformBufferIndex: bufferIndex,
            uniformSize: uniformSize,
            slots: slots
        )
    }

    private func checkoutTexture(device: any MTLDevice, width: Int, height: Int) -> (texture: any MTLTexture, gen: UInt64, managed: Bool)? {
        let key = TextureSizeKey(width: width, height: height)
        #if os(macOS)
        let useManaged = !device.hasUnifiedMemory
        #else
        let useManaged = false
        #endif

        lock.lock()
        let gen = trimGeneration
        if var bucket = texturePool[key], let tex = bucket.popLast() {
            if bucket.isEmpty { texturePool.removeValue(forKey: key) } else { texturePool[key] = bucket }
            pooledTextureCount -= 1
            lock.unlock()
            return (tex, gen, useManaged)
        }
        lock.unlock()

        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .rgba8Unorm,
            width: width,
            height: height,
            mipmapped: false
        )
        desc.usage = [.renderTarget]
        #if os(macOS)
        desc.storageMode = useManaged ? .managed : .shared
        #else
        desc.storageMode = .shared
        #endif
        guard let tex = device.makeTexture(descriptor: desc) else { return nil }
        return (tex, gen, useManaged)
    }

    private func returnTexture(_ texture: any MTLTexture, gen: UInt64) {
        let key = TextureSizeKey(width: texture.width, height: texture.height)
        lock.lock()
        defer { lock.unlock() }
        guard trimGeneration == gen, pooledTextureCount < maxPooledTextures else { return }
        texturePool[key, default: []].append(texture)
        pooledTextureCount += 1
    }

    private func executeMetalRender(
        device: any MTLDevice,
        queue: any MTLCommandQueue,
        pipeline: CompiledPipeline,
        uniforms: NvShaderUniformsView?,
        width: Int,
        height: Int,
        timeS: Float,
        displayScale: Float
    ) -> Data? {
        guard let checked = checkoutTexture(device: device, width: width, height: height) else {
            return nil
        }
        defer { returnTexture(checked.texture, gen: checked.gen) }

        guard let cmdBuf = queue.makeCommandBuffer() else { return nil }
        let pass = MTLRenderPassDescriptor()
        pass.colorAttachments[0].texture = checked.texture
        pass.colorAttachments[0].loadAction = .clear
        pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
        pass.colorAttachments[0].storeAction = .store

        guard let encoder = cmdBuf.makeRenderCommandEncoder(descriptor: pass) else { return nil }
        encoder.setRenderPipelineState(pipeline.pipelineState)
        encoder.setCullMode(.none)
        encoder.setViewport(MTLViewport(
            originX: 0, originY: 0,
            width: Double(width), height: Double(height),
            znear: 0, zfar: 1
        ))

        if let bufIdx = pipeline.uniformBufferIndex, pipeline.uniformSize > 0 {
            withUnsafeTemporaryAllocation(byteCount: pipeline.uniformSize, alignment: 16) { tmp in
                NvMetalUniformPacker.pack(
                    slots: pipeline.slots,
                    totalSize: pipeline.uniformSize,
                    width: Float(width),
                    height: Float(height),
                    timeS: timeS,
                    displayScale: displayScale,
                    uniforms: uniforms,
                    into: tmp
                )
                encoder.setFragmentBytes(tmp.baseAddress!, length: pipeline.uniformSize, index: bufIdx)
            }
        }

        encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
        encoder.endEncoding()

        #if os(macOS)
        if checked.managed, let blit = cmdBuf.makeBlitCommandEncoder() {
            blit.synchronize(resource: checked.texture)
            blit.endEncoding()
        }
        #endif

        cmdBuf.commit()
        cmdBuf.waitUntilCompleted()
        guard cmdBuf.status == .completed else { return nil }

        let bytesPerRow = width * 4
        var out = Data(count: bytesPerRow * height)
        out.withUnsafeMutableBytes { dst in
            checked.texture.getBytes(
                dst.baseAddress!,
                bytesPerRow: bytesPerRow,
                from: MTLRegionMake2D(0, 0, width, height),
                mipmapLevel: 0
            )
        }
        return out
    }
    #endif
}
