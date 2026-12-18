import CNvAbi
import CoreGraphics
import Foundation
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewSwiftUI

/// In-memory scene backing `NvSceneCanvasView` + `NvCanvasPaintComponent` with real
/// `NvCanvasTables.Canvas` rows and `nv.res.draw_list` flat resources.
internal final class CanvasSceneState: SceneSurface, @unchecked Sendable {
    internal static let drawListResourceId: UInt32 = 1

    private var generation: UInt32 = 0

    func rebuild(drawListBytes: [UInt8], stageSize: CGSize, cornerRadius: Float = 12.0) -> UInt32 {
        withLock {
            clearNodes()
            if drawListBytes.isEmpty {
                resources.removeValue(forKey: Self.drawListResourceId)
            } else {
                resources[Self.drawListResourceId] = (NvDrawList.kind.value, drawListBytes)
            }
            dirtyResources = [Self.drawListResourceId]
            generation &+= 1
            nextFrame()

            let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : CanvasShowcaseConfig.defaultStageSize.width)
            let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : CanvasShowcaseConfig.defaultStageSize.height)
            let bounds = CGRect(x: 0, y: 0, width: width, height: height)

            let root = addNode(parent: .null, rect: bounds)
            let canvasNode = addNode(parent: root, rect: bounds)
            setChildren(root, [canvasNode])

            visual(canvasNode) { w in
                Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
            }
            edit(
                NvCanvasTables.Canvas.key,
                words: NvCanvasTables.Canvas.words,
                sparse: true,
                defaults: NvCanvasTables.Canvas.defaults,
                canvasNode,
                primary: true
            ) { w in
                Self.put(&w, NvCanvasTables.Canvas.drawList, Self.drawListResourceId)
                Self.put(&w, NvCanvasTables.Canvas.generation, generation)
            }
            return generation
        }
    }
}

/// Bridges `CanvasShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvCanvasPaintComponent`, rendering `nv.res.draw_list` payloads through `NativeViewCanvasAppleCore`.
@MainActor
public final class CanvasShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvCanvasPaintComponent
    @Published public private(set) var metrics: DrawListMetrics
    @Published public private(set) var generation: UInt32 = 0
    internal let state: CanvasSceneState
    private var lastSize: CGSize = CanvasShowcaseConfig.defaultStageSize

    public init(
        initialConfig: CanvasShowcaseConfig = CanvasShowcaseConfig(),
        stageSize: CGSize = CanvasShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        self.state = CanvasSceneState()
        self.lastSize = stageSize
        self.paintComponent = NvCanvasPaintComponent()
        let encoded = CanvasSceneBuilder.encode(config: initialConfig, size: stageSize)
        self.metrics = encoded.metrics
        self.generation = self.state.rebuild(
            drawListBytes: encoded.bytes,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(config: CanvasShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        lastSize.adopt(stageSize)
        let encoded = CanvasSceneBuilder.encode(config: config, size: lastSize)
        metrics = encoded.metrics
        generation = state.rebuild(
            drawListBytes: encoded.bytes,
            stageSize: lastSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }

    /// Publishes an explicit raw `nv.res.draw_list` payload (e.g. canonical 96x96 parity test).
    public func publishRaw(
        bytes: [UInt8],
        metrics: DrawListMetrics,
        stageSize: CGSize,
        cornerRadius: Float = 0.0
    ) {
        lastSize = stageSize
        self.metrics = metrics
        generation = state.rebuild(
            drawListBytes: bytes,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }
}
