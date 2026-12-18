import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewImageApple
import NativeViewImageSwiftUI
import NativeViewSwiftUI

/// In-memory scene backing `NvSceneCanvasView` + `NvImagePaintComponent`.
internal final class ImageSceneState: SceneSurface, @unchecked Sendable {
    private var generation: UInt32 = 0

    func rebuild(
        config: ImageShowcaseConfig,
        stageSize: CGSize,
        fitOverride: FitOption? = nil,
        cornerRadiusOverride: Float? = nil,
        useDataUri: Bool = false
    ) -> UInt32 {
        withLock {
            clearNodes()

            generation &+= 1
            nextFrame()

            let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : 180.0)
            let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : 180.0)
            let bounds = CGRect(x: 0, y: 0, width: width, height: height)

            let root = addNode(parent: .null, rect: bounds)
            let imageNode = addNode(parent: root, rect: bounds)
            setChildren(root, [imageNode])

            let radius = cornerRadiusOverride ?? config.cornerRadius
            let fit = fitOverride ?? config.fit
            let altSpan = intern(config.altText)
            // IDs 1..4: inline encoded PNG bytes; IDs 11..14: data:image/png;base64,... URIs.
            let resId = config.preset.rawValue + (useDataUri ? 10 : 0)
            let asset = ImagePresetAssets.asset(for: config.preset)
            resources = [resId: (NvImageSource.kind.value, useDataUri ? asset.uriResource : asset.encodedResource)]

            visual(root) { w in
                Self.put(&w, NvTables.Visual.background, imageStageBackdropRgba)
            }

            visual(imageNode) { w in
                Self.put(&w, NvTables.Visual.borderRadius, radius.bitPattern)
            }

            edit(
                NvImageTables.Image.key,
                words: NvImageTables.Image.words,
                sparse: true,
                defaults: NvImageTables.Image.defaults,
                imageNode,
                primary: true
            ) { w in
                Self.put(&w, NvImageTables.Image.src, resId)
                Self.putStr(&w, NvImageTables.Image.alt, altSpan)
                Self.put(&w, NvImageTables.Image.fit, fit.rawValue)
                Self.put(&w, NvImageTables.Image.sampling, config.sampling.rawValue)
                if let tint = config.tint.packedRgba {
                    Self.put(&w, NvImageTables.Image.tint, tint)
                }
            }

            return generation
        }
    }
}

/// Bridges `ImageShowcaseConfig` directly into a live `NvSurfaceController` registered with `NvImagePaintComponent`.
@MainActor
public final class ImageShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvImagePaintComponent
    @Published public private(set) var generation: UInt32 = 0
    internal let state: ImageSceneState
    private var lastSize: CGSize

    public init(
        initialConfig: ImageShowcaseConfig = ImageShowcaseConfig(),
        stageSize: CGSize? = nil,
        fitOverride: FitOption? = nil,
        cornerRadiusOverride: Float? = nil,
        imageCache: NvImageCache = NvImageCache(maxEntries: 32, maxBytes: 16 * 1024 * 1024, observeSystemPressure: false),
        useDataUri: Bool = false
    ) throws {
        let state = ImageSceneState()
        self.state = state
        let resolvedSize = stageSize ?? initialConfig.stage.size
        self.lastSize = resolvedSize
        self.paintComponent = NvImagePaintComponent(imageCache: imageCache)
        self.generation = self.state.rebuild(
            config: initialConfig,
            stageSize: resolvedSize,
            fitOverride: fitOverride,
            cornerRadiusOverride: cornerRadiusOverride,
            useDataUri: useDataUri
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(
        config: ImageShowcaseConfig,
        stageSize: CGSize? = nil,
        fitOverride: FitOption? = nil,
        cornerRadiusOverride: Float? = nil,
        useDataUri: Bool = false
    ) {
        lastSize.adopt(stageSize)
        generation = state.rebuild(
            config: config,
            stageSize: lastSize,
            fitOverride: fitOverride,
            cornerRadiusOverride: cornerRadiusOverride,
            useDataUri: useDataUri
        )
        controller.store.sync()
    }
}
