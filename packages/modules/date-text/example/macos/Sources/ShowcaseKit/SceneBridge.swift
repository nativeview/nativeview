import CNvAbi
import CoreGraphics
import Foundation
import NativeViewDateTextApple
import NativeViewDateTextWatchOS
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewWatchOS

/// In-memory scene backing `NvSceneCanvasView` + `NvDateTextPaintComponent`
/// with real `NvDateTextTables.DateText` rows and ancestor `NvTables.Typography` inheritance.
internal final class DateTextSceneState: SceneSurface, @unchecked Sendable {
    private var generation: UInt32 = 0
    private var stageSize = DateTextShowcaseConfig.defaultStageSize

    func rebuild(
        config: DateTextShowcaseConfig,
        stageSize proposed: CGSize?,
        cornerRadius: Float = 12.0
    ) -> UInt32 {
        withLock {
            let stageSize = self.stageSize.adopt(proposed)
            clearNodes()

            generation &+= 1
            nextFrame()

            let width = max(
                1.0,
                (stageSize.width.isFinite && stageSize.width > 0)
                    ? stageSize.width
                    : DateTextShowcaseConfig.defaultStageSize.width
            )
            let height = max(
                1.0,
                (stageSize.height.isFinite && stageSize.height > 0)
                    ? stageSize.height
                    : DateTextShowcaseConfig.defaultStageSize.height
            )
            let bounds = CGRect(x: 0, y: 0, width: width, height: height)
            let padX = min(20.0, width * 0.08)
            let padY = min(14.0, height * 0.12)
            let stageRect = CGRect(
                x: padX,
                y: padY,
                width: max(1.0, width - padX * 2.0),
                height: max(1.0, height - padY * 2.0)
            )

            let root = addNode(parent: .null, rect: bounds)
            let dateTextNode = addNode(parent: root, rect: stageRect)
            setChildren(root, [dateTextNode])

            let model = config.primaryModel
            let fallbackSpan = intern(model.fallback)

            // Root paints dark stage backdrop + sets ancestor Typography so `NvDateTextPaintComponent`
            // inherits color, fontSize, fontWeight, and center alignment from the scene tree.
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
                    | NvTables.Typography.fontSize.explicitMask
                    | NvTables.Typography.fontWeight.explicitMask
                    | NvTables.Typography.textAlign.explicitMask
                Self.put(&w, NvTables.Typography.color, dateTextStageColor.packed)
                Self.put(&w, NvTables.Typography.fontSize, Float(38.0).bitPattern)
                Self.put(&w, NvTables.Typography.fontWeight, 700)
                Self.put(&w, NvTables.Typography.textAlign, NvTextAlign.center.rawValue)
            }

            edit(
                NvDateTextTables.DateText.key,
                words: NvDateTextTables.DateText.words,
                sparse: true,
                defaults: NvDateTextTables.DateText.defaults,
                dateTextNode,
                primary: true
            ) { w in
                Self.putI64(&w, NvDateTextTables.DateText.startEpochS, model.startEpochS)
                Self.putI64(&w, NvDateTextTables.DateText.targetEpochS, model.targetEpochS)
                Self.put(&w, NvDateTextTables.DateText.mode, model.mode.rawValue)
                Self.putStr(&w, NvDateTextTables.DateText.fallback, fallbackSpan)
            }

            return generation
        }
    }
}

/// Bridges `DateTextShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvDateTextPaintComponent`.
@MainActor
public final class DateTextShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvDateTextPaintComponent
    public let fixedNowEpochS: Int64?
    @Published public private(set) var generation: UInt32 = 0
    internal let state: DateTextSceneState

    public init(
        initialConfig: DateTextShowcaseConfig = DateTextShowcaseConfig(),
        stageSize: CGSize = DateTextShowcaseConfig.defaultStageSize,
        fixedNowEpochS: Int64? = nil,
        cornerRadius: Float = 12.0
    ) throws {
        let state = DateTextSceneState()
        self.state = state
        self.fixedNowEpochS = fixedNowEpochS
        self.paintComponent = NvDateTextPaintComponent(fixedNowEpochS: fixedNowEpochS)
        self.generation = self.state.rebuild(
            config: initialConfig,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(config: DateTextShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        generation = state.rebuild(config: config, stageSize: stageSize, cornerRadius: cornerRadius)
        controller.store.sync()
    }
}
