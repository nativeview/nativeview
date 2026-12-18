import CNvAbi
import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewChartsSwiftUI
import NativeViewHost
import NativeViewHostAbi
import NativeViewShowcase
import NativeViewSwiftUI

/// In-memory scene backing `NvSceneCanvasView` + `NvChartPaintComponent`
/// with real `NvChartsTables.Chart` rows and flat `nv.res.chart_spec` / `nv.res.chart_palette` resources.
internal final class ChartsSceneState: SceneSurface, @unchecked Sendable {
    internal static let specResourceId: UInt32 = 1
    internal static let paletteResourceId: UInt32 = 2

    private var generation: UInt32 = 0

    func rebuild(
        specBytes: [UInt8],
        paletteBytes: [UInt8],
        title: String,
        ariaLabel: String,
        selected: NvChartSelection?,
        stageSize: CGSize,
        cornerRadius: Float = 12.0,
        specDirty: Bool = true,
        paletteDirty: Bool = true
    ) -> UInt32 {
        withLock {
            clearNodes()

            if specBytes.isEmpty {
                resources.removeValue(forKey: Self.specResourceId)
            } else {
                resources[Self.specResourceId] = (NvChartsTables.Chart.specResourceKind.value, specBytes)
            }
            if paletteBytes.isEmpty {
                resources.removeValue(forKey: Self.paletteResourceId)
            } else {
                resources[Self.paletteResourceId] = (NvChartsTables.Chart.paletteResourceKind.value, paletteBytes)
            }

            dirtyResources = []
            if specDirty { dirtyResources.append(Self.specResourceId) }
            if paletteDirty { dirtyResources.append(Self.paletteResourceId) }

            generation &+= 1
            nextFrame()

            let width = max(1.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : ChartsShowcaseConfig.defaultStageSize.width)
            let height = max(1.0, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : ChartsShowcaseConfig.defaultStageSize.height)
            let bounds = CGRect(x: 0, y: 0, width: width, height: height)

            let root = addNode(parent: .null, rect: bounds)
            let chartNode = addNode(parent: root, rect: bounds)
            setChildren(root, [chartNode])

            let titleSpan = intern(title)
            let ariaSpan = intern(ariaLabel)

            visual(chartNode) { w in
                Self.put(&w, NvTables.Visual.borderRadius, cornerRadius.bitPattern)
            }

            edit(
                NvChartsTables.Chart.key,
                words: NvChartsTables.Chart.words,
                sparse: true,
                defaults: NvChartsTables.Chart.defaults,
                chartNode,
                primary: true
            ) { w in
                Self.put(&w, NvChartsTables.Chart.spec, Self.specResourceId)
                Self.put(&w, NvChartsTables.Chart.palette, Self.paletteResourceId)
                Self.putStr(&w, NvChartsTables.Chart.title, titleSpan)
                Self.putStr(&w, NvChartsTables.Chart.ariaLabel, ariaSpan)
                if let selected {
                    Self.put(&w, NvChartsTables.Chart.selectedGroup, UInt32(selected.groupIdx))
                    Self.put(&w, NvChartsTables.Chart.selectedItem, UInt32(selected.itemIdx))
                }
            }

            return generation
        }
    }
}

/// Bridges `ChartsShowcaseConfig` updates directly into a live `NvSurfaceController` registered
/// with `NvChartPaintComponent`, and exposes the decoded `NvChartModel` for `NvChartView`.
@MainActor
public final class ChartsShowcaseSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    public let paintComponent: NvChartPaintComponent
    @Published public private(set) var metrics: ChartSpecMetrics
    @Published public private(set) var generation: UInt32 = 0
    @Published public private(set) var decodedModel: NvChartModel?
    internal let state: ChartsSceneState
    private var lastSize: CGSize
    private var lastSpecParams: ChartSpecParams
    private var lastSpecBytes: [UInt8]
    private var lastDecodedSpec: NvChartSpecModel?
    private var lastPalettePreset: ChartPalettePreset
    private var lastPaletteBytes: [UInt8]

    public init(
        initialConfig: ChartsShowcaseConfig = ChartsShowcaseConfig(),
        stageSize: CGSize = ChartsShowcaseConfig.defaultStageSize,
        cornerRadius: Float = 12.0
    ) throws {
        let state = ChartsSceneState()
        self.state = state
        self.lastSize = stageSize
        self.paintComponent = NvChartPaintComponent()

        let encodedSpec = ChartSpecEncoder.encodeSpec(params: initialConfig.specParams)
        let paletteBytes = ChartSpecEncoder.encodePalette(initialConfig.palette.palette)
        self.lastSpecParams = initialConfig.specParams
        self.lastSpecBytes = encodedSpec.bytes
        self.lastDecodedSpec = NvChartSpecModel.decode(bytes: encodedSpec.bytes)
        self.lastPalettePreset = initialConfig.palette
        self.lastPaletteBytes = paletteBytes
        self.metrics = encodedSpec.metrics
        self.decodedModel = self.lastDecodedSpec.map {
            NvChartModel(
                spec: $0,
                palette: initialConfig.palette.palette,
                title: initialConfig.kind.showcaseTitle,
                ariaLabel: initialConfig.kind.showcaseTitle,
                selected: initialConfig.selected
            )
        }
        self.generation = self.state.rebuild(
            specBytes: encodedSpec.bytes,
            paletteBytes: paletteBytes,
            title: initialConfig.kind.showcaseTitle,
            ariaLabel: initialConfig.kind.showcaseTitle,
            selected: initialConfig.selected,
            stageSize: stageSize,
            cornerRadius: cornerRadius,
            specDirty: true,
            paletteDirty: true
        )
        self.controller = try NvSurfaceController(scene: state, components: NvSwiftUIComponentRegistry([paintComponent]))
        self.controller.store.sync()
    }

    public func update(config: ChartsShowcaseConfig, stageSize: CGSize? = nil, cornerRadius: Float = 12.0) {
        lastSize.adopt(stageSize)
        let specChanged = config.specParams != lastSpecParams
        if specChanged {
            let encoded = ChartSpecEncoder.encodeSpec(params: config.specParams)
            lastSpecParams = config.specParams
            lastSpecBytes = encoded.bytes
            lastDecodedSpec = NvChartSpecModel.decode(bytes: encoded.bytes)
            metrics = encoded.metrics
        }
        let paletteChanged = config.palette != lastPalettePreset
        if paletteChanged {
            lastPalettePreset = config.palette
            lastPaletteBytes = ChartSpecEncoder.encodePalette(config.palette.palette)
        }
        decodedModel = lastDecodedSpec.map {
            NvChartModel(
                spec: $0,
                palette: config.palette.palette,
                title: config.kind.showcaseTitle,
                ariaLabel: config.kind.showcaseTitle,
                selected: config.selected
            )
        }
        generation = state.rebuild(
            specBytes: lastSpecBytes,
            paletteBytes: lastPaletteBytes,
            title: config.kind.showcaseTitle,
            ariaLabel: config.kind.showcaseTitle,
            selected: config.selected,
            stageSize: lastSize,
            cornerRadius: cornerRadius,
            specDirty: specChanged,
            paletteDirty: paletteChanged
        )
        controller.store.sync()
    }
}
