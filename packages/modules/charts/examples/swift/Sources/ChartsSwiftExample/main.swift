import Foundation
import NativeViewChartsDirect
import NativeViewHost
import NativeViewHostAbi

private final class LocalChartsTransport: NvServiceTransport, @unchecked Sendable {
    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == ChartsDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case ChartsDirectConstants.methodRenderStandaloneSvgThemed:
            var r = WireReader(request)
            let spec = try ChartSpec.decodeWire(from: &r)
            _ = try r.readU32()
            _ = try r.readF32()
            _ = try r.readF32()
            try r.requireEnd()
            let title = spec.series.first?.name ?? "Chart"
            return Array("<svg xmlns=\"http://www.w3.org/2000/svg\"><text>\(title)</text></svg>".utf8)
        case ChartsDirectConstants.methodLayoutTreemap:
            var r = WireReader(request)
            let gn = Int(try r.readU32())
            var groups: [TreemapGroupInput] = []
            for _ in 0..<gn { groups.append(try TreemapGroupInput.decodeWire(from: &r)) }
            let tn = Int(try r.readU32())
            var tiles: [TreemapTileInput] = []
            for _ in 0..<tn { tiles.append(try TreemapTileInput.decodeWire(from: &r)) }
            _ = try r.readU32()
            _ = try r.readF32()
            _ = try r.readF32()
            try r.requireEnd()
            let out = TreemapLayout(
                groups: groups.map {
                    TreemapGroupLayout(
                        groupIdx: $0.groupIdx,
                        rect: NormRect(x: 0, y: 0, w: 1, h: 1),
                        headerRect: NormRect(x: 0, y: 0, w: 1, h: 0.1),
                        contentRect: NormRect(x: 0, y: 0.1, w: 1, h: 0.9),
                        colorSlot: $0.colorSlot,
                        showHeader: true,
                        tileStart: 0,
                        tileEnd: UInt32(tiles.count)
                    )
                },
                tiles: tiles.map {
                    TreemapTileLayout(
                        groupIdx: $0.groupIdx,
                        itemIdx: $0.itemIdx,
                        rect: NormRect(x: 0, y: 0.1, w: 0.5, h: 0.9),
                        colorSlot: $0.colorSlot,
                        hatched: $0.hatched,
                        showLabel: true,
                        showDetail: true
                    )
                }
            )
            try out.encodeWire(into: &w)
            return w.bytes
        case ChartsDirectConstants.methodFormatAxisValue:
            var r = WireReader(request)
            _ = try r.readF64()
            _ = try r.readU32()
            try r.requireEnd()
            return Array("2KB".utf8)
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@main
struct ChartsSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalChartsTransport())

        // #region quickstart
        let charts = ChartsClient()

        let spec = ChartSpec(
            kind: .bar,
            horizontal: false,
            showGrid: true,
            showAxes: true,
            showLegend: true,
            yScale: .linear,
            yFormat: .number,
            weighting: .sqrt,
            yMin: nil,
            yMax: nil,
            xTitle: "",
            yTitle: "",
            xLabels: ["Q1", "Q2", "Q3", "Q4"],
            yLabels: [],
            series: [
                ChartSeries(
                    name: "Revenue",
                    colorSlot: .series0,
                    areaFill: false,
                    dashed: false,
                    points: [
                        ChartPoint(x: 0, y: 42, label: ""),
                        ChartPoint(x: 1, y: 58, label: ""),
                        ChartPoint(x: 2, y: 71, label: ""),
                        ChartPoint(x: 3, y: 84, label: ""),
                    ]
                ),
            ],
            referenceLines: [],
            treemapGroups: [],
            heatmapCells: []
        )

        let svg = try charts.renderStandaloneSvgThemed(spec: spec, theme: .dark, width: 640, height: 320)
        precondition(svg.hasPrefix("<svg ") && svg.contains("Revenue"))

        let treemap = try charts.layoutTreemap(
            groups: [TreemapGroupInput(groupIdx: 0, colorSlot: .series0, label: "Core")],
            items: [TreemapTileInput(groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: .series0, hatched: false, label: "runtime", detail: "60 KB")],
            weighting: .sqrt,
            refWidth: 640,
            refHeight: 360
        )
        precondition(treemap.tiles.count == 1)

        let label = try charts.formatAxisValue(value: 2048.0, format: .bytes)
        precondition(label == "2KB")
        // #endregion quickstart

        print("Swift ChartsClient example passed (\(svg.count) B SVG)")
    }
}
