import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewShaderApple
import NativeViewShaderSwiftUI
import NativeViewSwiftUI

/// In-memory scene backing `NvSceneCanvasView` + `NvShaderSwiftUIPaintComponent` without requiring
/// an external `libnv_runtime` dynamic library.
internal final class SceneState: SceneSurface, @unchecked Sendable {
    internal static let sourceResourceId: UInt32 = 1
    internal static let uniformsResourceId: UInt32 = 2

    private var lastSourceBytes: [UInt8] = []
    private var lastUniformBytes: [UInt8] = []
    private var onSceneReleased: (@Sendable () -> Void)?

    func setOnSceneReleased(_ handler: (@Sendable () -> Void)?) {
        withLock { onSceneReleased = handler }
    }

    override func didReleaseScene() {
        withLock { onSceneReleased }?()
    }

    func rebuild(config: ShaderShowcaseConfig, stageSize: CGSize, customSourceBytes: [UInt8]? = nil) {
        withLock {
            clearNodes()
            dirtyResources = []
            nextFrame()

            let srcBytes = customSourceBytes ?? CustomShaderSources.encodedPlasmaSource()
            let uniformBytes = config.encodedUniformBytes()

            if srcBytes != lastSourceBytes || resources[Self.sourceResourceId] == nil {
                resources[Self.sourceResourceId] = (NvShaderTables.Shader.sourceResourceKind.value, srcBytes)
                lastSourceBytes = srcBytes
                dirtyResources.append(Self.sourceResourceId)
            }
            if uniformBytes != lastUniformBytes || resources[Self.uniformsResourceId] == nil {
                resources[Self.uniformsResourceId] = (NvShaderTables.Shader.uniformsResourceKind.value, uniformBytes)
                lastUniformBytes = uniformBytes
                dirtyResources.append(Self.uniformsResourceId)
            }

            let width = max(1, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : ShaderShowcaseConfig.stageSize.width)
            let height = max(1, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : ShaderShowcaseConfig.stageSize.height)

            let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
            visual(root) { w in
                Self.put(&w, NvTables.Visual.background, Rgba.pack(15, 23, 42, 255))
            }

            let shaderNode = addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: height))
            let radius = config.clipToBounds
                ? Float(min(max(config.cornerRadius, 0), min(width, height) * 0.5))
                : Float(0)
            visual(shaderNode) { w in
                Self.put(&w, NvTables.Visual.borderRadius, radius.bitPattern)
                Self.put(&w, NvTables.Visual.cornerCurve, config.cornerCurve.wireValue.rawValue)
                Self.put(&w, NvTables.Visual.borderWidth, Float(1.5).bitPattern)
                Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(148, 163, 184, 96))
            }
            edit(
                NvShaderTables.Shader.key,
                words: NvShaderTables.Shader.words,
                sparse: !NvShaderTables.Shader.dense,
                defaults: NvShaderTables.Shader.defaults,
                shaderNode,
                primary: true
            ) { w in
                Self.put(&w, NvShaderTables.Shader.preset, config.mode.preset.rawValue)
                Self.put(
                    &w,
                    NvShaderTables.Shader.source,
                    config.mode == .customPlasma ? Self.sourceResourceId : 0
                )
                Self.put(&w, NvShaderTables.Shader.uniforms, Self.uniformsResourceId)
                Self.put(&w, NvShaderTables.Shader.timeS, config.sanitizedTimeS.bitPattern)
                Self.put(&w, NvShaderTables.Shader.shaderFlags, config.shaderFlags.rawValue)
            }

            setChildren(root, [shaderNode])
        }
    }

    func bumpFrame() {
        withLock {
            dirtyResources = []
            nextFrame()
        }
    }
}

/// Published snapshot of renderer + paint component metrics shown in `diagnosticsPanel`.
public struct ShaderDiagnosticsSnapshot: Equatable, Sendable {
    public let gpuRenders: UInt64
    public let cpuFallbackRenders: UInt64
    public let cachedPipelines: Int
    public let pooledTextures: Int
    public let cachedFrameCount: Int

    public init(
        gpuRenders: UInt64 = 0,
        cpuFallbackRenders: UInt64 = 0,
        cachedPipelines: Int = 0,
        pooledTextures: Int = 0,
        cachedFrameCount: Int = 0
    ) {
        self.gpuRenders = gpuRenders
        self.cpuFallbackRenders = cpuFallbackRenders
        self.cachedPipelines = cachedPipelines
        self.pooledTextures = pooledTextures
        self.cachedFrameCount = cachedFrameCount
    }
}

private final class DiagnosticsWakeBox: @unchecked Sendable {
    private let lock = NSLock()
    private var pending = false
    weak var bridge: ShaderShowcaseSceneBridge?

    func trigger() {
        lock.lock()
        if pending {
            lock.unlock()
            return
        }
        pending = true
        lock.unlock()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.lock.lock()
            self.pending = false
            self.lock.unlock()
            MainActor.assumeIsolated {
                self.bridge?.refreshDiagnostics()
            }
        }
    }
}

/// Bridges `ShaderShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvShaderSwiftUIPaintComponent` and `NvShaderMetalRenderer` (real Metal GPU rendering).
@MainActor
public final class ShaderShowcaseSceneBridge: ObservableObject {
    public let renderer: NvShaderMetalRenderer
    public let paintComponent: NvShaderSwiftUIPaintComponent
    public let controller: NvSurfaceController
    @Published public private(set) var diagnostics = ShaderDiagnosticsSnapshot()
    internal let state: SceneState
    private let diagnosticsWakeBox = DiagnosticsWakeBox()
    private var lastSize: CGSize = ShaderShowcaseConfig.stageSize

    public init(
        initialConfig: ShaderShowcaseConfig = ShaderShowcaseConfig(),
        renderer: NvShaderMetalRenderer = NvShaderMetalRenderer()
    ) throws {
        self.state = SceneState()
        self.renderer = renderer
        self.paintComponent = NvShaderSwiftUIPaintComponent(renderer: renderer, maxCachedFrames: 32)
        self.state.rebuild(config: initialConfig, stageSize: ShaderShowcaseConfig.stageSize)
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.diagnosticsWakeBox.bridge = self
        let wakeBox = self.diagnosticsWakeBox
        self.state.setOnSceneReleased { wakeBox.trigger() }
        self.controller.store.sync()
        self.refreshDiagnostics()
    }

    public func update(
        config: ShaderShowcaseConfig,
        stageSize: CGSize? = nil,
        customSourceBytes: [UInt8]? = nil
    ) {
        lastSize.adopt(stageSize)
        state.rebuild(config: config, stageSize: lastSize, customSourceBytes: customSourceBytes)
        controller.store.sync()
        refreshDiagnostics()
    }

    /// Triggers a redraw without resetting the node's monotonic animation clock.
    public func requestAnimationTick() {
        state.bumpFrame()
        controller.store.sync()
        refreshDiagnostics()
    }

    /// Synchronizes `@Published diagnostics` with the latest renderer and frame-cache counters.
    public func refreshDiagnostics() {
        let currentStats = renderer.stats
        let next = ShaderDiagnosticsSnapshot(
            gpuRenders: currentStats.gpuRenders,
            cpuFallbackRenders: currentStats.cpuFallbackRenders,
            cachedPipelines: currentStats.cachedPipelines,
            pooledTextures: currentStats.pooledTextures,
            cachedFrameCount: paintComponent.cachedFrameCount
        )
        if diagnostics != next {
            diagnostics = next
        }
    }

    public var isMetalAvailable: Bool {
        renderer.isMetalAvailable
    }

    public var stats: NvShaderMetalRenderer.Stats {
        renderer.stats
    }

    public var cachedFrameCount: Int {
        paintComponent.cachedFrameCount
    }
}
