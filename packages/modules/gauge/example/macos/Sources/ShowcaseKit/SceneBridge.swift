import CNvAbi
import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewGaugeWatchOS
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewWatchOS

/// In-memory scene backing `NvSceneCanvasView` + `NvGaugePaintComponent`
/// with real `NvGaugeTables.Gauge` rows and ancestor `NvTables.Typography` color inheritance.
internal final class GaugeSceneState: SceneSurface, @unchecked Sendable {
    private var generation: UInt32 = 0
    private var stageSize = GaugeShowcaseConfig.defaultStageSize

    func rebuild(
        config: GaugeShowcaseConfig,
        stageSize proposed: CGSize?,
        cornerRadius: Float = 12.0
    ) -> UInt32 {
        withLock {
            let stageSize = self.stageSize.adopt(proposed)
            clearNodes()

            generation &+= 1
            nextFrame()

            let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : GaugeShowcaseConfig.defaultStageSize.width)
            let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : GaugeShowcaseConfig.defaultStageSize.height)
            let bounds = CGRect(x: 0, y: 0, width: width, height: height)

            let gaugeRect: CGRect
            if config.style.isCircular {
                let side = max(24.0, min(width - 48.0, height - 32.0))
                gaugeRect = CGRect(
                    x: (width - side) * 0.5,
                    y: (height - side) * 0.5,
                    width: side,
                    height: side
                )
            } else {
                let barW = max(32.0, width - 80.0)
                let barH = min(24.0, max(12.0, height * 0.14))
                gaugeRect = CGRect(
                    x: (width - barW) * 0.5,
                    y: (height - barH) * 0.5,
                    width: barW,
                    height: barH
                )
            }

            let root = addNode(parent: .null, rect: bounds)
            let gaugeNode = addNode(parent: root, rect: gaugeRect)
            setChildren(root, [gaugeNode])

            let model = config.model
            let labelSpan = intern(model.label)
            let valueTextSpan = intern(model.valueText)

            // Root paints dark stage backdrop + sets ancestor Typography.color for `Inherited` tint and valueText.
            visual(root) { w in
                Self.put(&w, NvTables.Visual.background, Rgba.pack(15, 23, 42))
                Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
            }

            edit(
                NvTables.Typography.key,
                words: NvTables.Typography.words,
                sparse: !NvTables.Typography.dense,
                defaults: NvTables.Typography.defaults,
                root
            ) { w in
                w[0] |= NvTables.Typography.color.explicitMask
                Self.put(&w, NvTables.Typography.color, gaugeInheritedTextColor.packed)
            }

            edit(
                NvGaugeTables.Gauge.key,
                words: NvGaugeTables.Gauge.words,
                sparse: true,
                defaults: NvGaugeTables.Gauge.defaults,
                gaugeNode,
                primary: true
            ) { w in
                Self.put(&w, NvGaugeTables.Gauge.value, model.value.bitPattern)
                Self.put(&w, NvGaugeTables.Gauge.min, model.min.bitPattern)
                Self.put(&w, NvGaugeTables.Gauge.max, model.max.bitPattern)
                Self.put(&w, NvGaugeTables.Gauge.style, model.style.rawValue)
                Self.putStr(&w, NvGaugeTables.Gauge.label, labelSpan)
                Self.putStr(&w, NvGaugeTables.Gauge.valueText, valueTextSpan)
                if let tint = model.tint {
                    Self.put(&w, NvGaugeTables.Gauge.tint, tint.packed)
                }
            }

            return generation
        }
    }
}

/// Bridges `GaugeShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvGaugePaintComponent`.
@MainActor
public final class GaugeShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvGaugePaintComponent
    @Published public private(set) var generation: UInt32 = 0
    internal let state: GaugeSceneState

    public init(
        initialConfig: GaugeShowcaseConfig = GaugeShowcaseConfig(),
        stageSize: CGSize = GaugeShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        let state = GaugeSceneState()
        self.state = state
        self.paintComponent = NvGaugePaintComponent()
        self.generation = self.state.rebuild(
            config: initialConfig,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(config: GaugeShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        generation = state.rebuild(config: config, stageSize: stageSize, cornerRadius: cornerRadius)
        controller.store.sync()
    }
}
