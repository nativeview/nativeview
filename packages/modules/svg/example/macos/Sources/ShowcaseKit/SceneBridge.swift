import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewSvgApple
import NativeViewSvgWatchOS
import NativeViewWatchOS

/// In-memory scene backing `NvSceneCanvasView` + `NvSvgPaintComponent` with real
/// `NvSvgTables.Svg` rows, inherited `NvTables.Typography.color`, RTL `SceneFacts`,
/// and `nv.res.svg_picture` flat resources.
internal final class SvgSceneState: SceneSurface, @unchecked Sendable {
    internal static let pictureResourceId: UInt32 = 1

    func rebuild(
        pictureBytes: [UInt8],
        config: SvgShowcaseConfig,
        stageSize: CGSize,
        cornerRadius: Float = 10.0
    ) {
        withLock {
            clearNodes()
            if pictureBytes.isEmpty {
                resources.removeValue(forKey: Self.pictureResourceId)
            } else {
                resources[Self.pictureResourceId] = (NvSvgPicture.kind.value, pictureBytes)
            }
            dirtyResources = [Self.pictureResourceId]
            nextFrame()

            let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : SvgShowcaseConfig.defaultStageSize.width)
            let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : SvgShowcaseConfig.defaultStageSize.height)
            let stageRect = CGRect(x: 0, y: 0, width: width, height: height)
            let svgRect = config.fitMode.svgRect(in: CGSize(width: width, height: height))

            let root = addNode(parent: .null, rect: stageRect)
            visual(root) { w in
                Self.put(&w, NvTables.Visual.background, Rgba.pack(13, 21, 36))
            }
            // Apply distinct inherited Typography.color on root so `tint == nil` (`Inherited`) is visible.
            edit(
                NvTables.Typography.key,
                words: NvTables.Typography.words,
                sparse: !NvTables.Typography.dense,
                defaults: NvTables.Typography.defaults,
                root
            ) { w in
                Self.put(&w, NvTables.Typography.color, inheritedTextColorRgba)
                w[0] |= UInt32(1) << UInt32(NvTables.Typography.color.explicitBit)
            }

            let svgNode = addNode(parent: root, rect: svgRect)
            setChildren(root, [svgNode])

            visual(svgNode) { w in
                Self.put(&w, NvTables.Visual.background, Rgba.pack(20, 31, 52))
                Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
                Self.put(&w, NvTables.Visual.borderWidth, Float(1.0).bitPattern)
                Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(148, 163, 184, 68))
            }
            edit(
                NvSvgTables.Svg.key,
                words: NvSvgTables.Svg.words,
                sparse: true,
                defaults: NvSvgTables.Svg.defaults,
                svgNode,
                primary: true
            ) { w in
                Self.put(&w, NvSvgTables.Svg.picture, Self.pictureResourceId)
                if let tint = config.tint.rgba {
                    Self.put(&w, NvSvgTables.Svg.tint, tint)
                } else {
                    let f = NvSvgTables.Svg.tint
                    w[Int(f.word)] &= ~(UInt32(1) << f.shift)
                    w[Int(f.valWord)] = 0
                }
                Self.put(&w, NvSvgTables.Svg.mirrorDirectional, config.mirrorDirectional ? 1 : 0)
            }
            let dir: UInt8 = config.isRtl ? UInt8(nvLayoutDirRtl) : 0
            for slot in rows.indices { layoutDirections[slot] = dir }
        }
    }
}

/// Bridges `SvgShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvSvgPaintComponent`, rendering `nv.res.svg_picture` through `NativeViewSvgAppleCore`.
@MainActor
public final class SvgShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvSvgPaintComponent
    @Published public private(set) var metrics: PictureMetrics
    internal let state: SvgSceneState
    private var lastSize: CGSize = SvgShowcaseConfig.defaultStageSize

    public init(
        initialConfig: SvgShowcaseConfig = SvgShowcaseConfig(),
        stageSize: CGSize = SvgShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 10.0
    ) throws {
        let state = SvgSceneState()
        self.state = state
        self.lastSize = stageSize
        self.paintComponent = NvSvgPaintComponent()
        let encoded = SvgSceneBuilder.encode(config: initialConfig)
        self.metrics = encoded.metrics
        self.state.rebuild(
            pictureBytes: encoded.bytes,
            config: initialConfig,
            stageSize: stageSize,
            cornerRadius: cornerRadius
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(config: SvgShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 10.0) {
        lastSize.adopt(stageSize)
        let encoded = SvgSceneBuilder.encode(config: config)
        metrics = encoded.metrics
        state.rebuild(
            pictureBytes: encoded.bytes,
            config: config,
            stageSize: lastSize,
            cornerRadius: cornerRadius
        )
        controller.store.sync()
    }
}
