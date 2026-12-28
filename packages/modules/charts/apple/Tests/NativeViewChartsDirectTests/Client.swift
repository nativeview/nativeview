import CNvAbi
import Darwin
import Foundation
import NativeViewChartsDirect
import NativeViewHost
import NativeViewHostAbi
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot(from file: String = #filePath) -> URL? {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

private func makeBarSpec() -> ChartSpec {
    ChartSpec(
        kind: .bar,
        horizontal: false,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        showBarLabels: false,
        showCrosshair: false,
        yScale: .linear,
        yFormat: .number,
        y2Scale: .linear,
        y2Format: .auto,
        weighting: .sqrt,
        yMin: nil,
        yMax: nil,
        y2Min: nil,
        y2Max: nil,
        innerRadiusRatio: 0,
        paddingAngle: 0,
        centerMetric: "",
        centerLabel: "",
        xTitle: "Quarter",
        yTitle: "USD",
        y2Title: "",
        xLabels: ["Q1", "Q2", "Q3", "Q4"],
        yLabels: [],
        series: [
            ChartSeries(
                name: "Revenue",
                colorSlot: .series0,
                areaFill: false,
                dashed: false,
                kind: .inherit,
                yAxis: .left,
                smooth: false,
                points: [
                    ChartPoint(x: 0, y: 42, label: "", colorSlot: nil),
                    ChartPoint(x: 1, y: 58, label: "", colorSlot: nil),
                    ChartPoint(x: 2, y: 71, label: "", colorSlot: nil),
                    ChartPoint(x: 3, y: 84, label: "", colorSlot: nil),
                ]
            ),
        ],
        referenceLines: [
            ChartReferenceLine(axis: .y, value: 75, colorSlot: .threshold, dashed: true, label: "Goal"),
        ],
        treemapGroups: [],
        heatmapCells: []
    )
}

final class ChartsClientTests: XCTestCase {
    func testChartsClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_CHARTS_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_charts.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build charts` to execute live Swift ChartsClient tests.")
        }

        guard let rtHandle = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL),
              let getIfaceSym = dlsym(rtHandle, "nv_runtime_get_interface")
        else {
            XCTFail("Failed to open libnv_runtime at \(runtimePath)")
            return
        }
        let getIface = unsafeBitCast(getIfaceSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getIface(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let mod = try ChartsModule.load(path: modulePath)
        try mod.reregister()

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create failed")
            mod.unregister()
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            mod.unregister()
        }
        let client = ChartsClient(transport: router)

        // 1. Default palettes and tile visibility
        let dark = try client.defaultPalette(.dark)
        let light = try client.defaultPalette(.light)
        XCTAssertNotEqual(dark.bg, light.bg)

        let vis = try client.tileLabelVisibility(pxW: 80, pxH: 48, hasDetail: true)
        XCTAssertTrue(vis.showLabel && vis.showDetail)
        let tiny = try client.tileLabelVisibility(pxW: 20, pxH: 12, hasDetail: true)
        XCTAssertFalse(tiny.showLabel || tiny.showDetail)

        // 2. Standalone SVG and Web SVG rendering
        let bar = makeBarSpec()
        let svgDark = try client.renderStandaloneSvgThemed(spec: bar, theme: .dark, width: 640, height: 320)
        XCTAssertTrue(svgDark.hasPrefix("<svg "))
        XCTAssertTrue(svgDark.hasSuffix("</svg>"))
        XCTAssertTrue(svgDark.contains("Revenue"))
        XCTAssertTrue(svgDark.contains("Goal"))

        let svgLight = try client.renderStandaloneSvg(spec: bar, palette: light, width: 640, height: 320)
        XCTAssertTrue(svgLight.contains("#ffffff"))

        let hm = ChartSpec(
            kind: .heatmap,
            horizontal: false,
            showGrid: false,
            showAxes: false,
            showLegend: false,
            showBarLabels: false,
            showCrosshair: false,
            yScale: .linear,
            yFormat: .auto,
            y2Scale: .linear,
            y2Format: .auto,
            weighting: .sqrt,
            yMin: nil,
            yMax: nil,
            y2Min: nil,
            y2Max: nil,
            innerRadiusRatio: 0,
            paddingAngle: 0,
            centerMetric: "",
            centerLabel: "",
            xTitle: "",
            yTitle: "",
            y2Title: "",
            xLabels: ["Mon", "Tue"],
            yLabels: ["API", "DB"],
            series: [],
            referenceLines: [],
            treemapGroups: [],
            heatmapCells: [
                ChartHeatmapCell(row: 0, col: 0, value: 12, colorSlot: .series0, label: "12"),
                ChartHeatmapCell(row: 1, col: 1, value: 41, colorSlot: .series2, label: "41"),
            ]
        )
        let webSvg = try client.renderWebSvg(
            spec: hm,
            title: "Errors",
            ariaLabel: "Service errors",
            width: 320,
            height: 180,
            options: WebSvgOptions(interactive: true, selected: ChartSelection(groupIdx: 1, itemIdx: 1))
        )
        XCTAssertTrue(webSvg.contains("var(--nv-chart-"))
        XCTAssertTrue(webSvg.contains("data-selected=\"true\""))

        // 3. Treemap layout & hit-testing
        let layout = try client.layoutTreemap(
            groups: [
                TreemapGroupInput(groupIdx: 0, colorSlot: .series0, label: "Core"),
                TreemapGroupInput(groupIdx: 1, colorSlot: .series1, label: "Modules"),
            ],
            items: [
                TreemapTileInput(groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: .series0, hatched: false, label: "runtime", detail: "60 KB"),
                TreemapTileInput(groupIdx: 0, itemIdx: 1, weight: 30, colorSlot: .series2, hatched: true, label: "codec", detail: "30 KB"),
                TreemapTileInput(groupIdx: 1, itemIdx: 0, weight: 45, colorSlot: .series1, hatched: false, label: "charts", detail: "45 KB"),
            ],
            weighting: .sqrt,
            refWidth: 640,
            refHeight: 360
        )
        XCTAssertEqual(layout.groups.count, 2)
        XCTAssertEqual(layout.tiles.count, 3)

        let tmSpec = ChartSpec(
            kind: .treemap,
            horizontal: false,
            showGrid: false,
            showAxes: false,
            showLegend: false,
            showBarLabels: false,
            showCrosshair: false,
            yScale: .linear,
            yFormat: .auto,
            y2Scale: .linear,
            y2Format: .auto,
            weighting: .raw,
            yMin: nil,
            yMax: nil,
            y2Min: nil,
            y2Max: nil,
            innerRadiusRatio: 0,
            paddingAngle: 0,
            centerMetric: "",
            centerLabel: "",
            xTitle: "",
            yTitle: "",
            y2Title: "",
            xLabels: [],
            yLabels: [],
            series: [],
            referenceLines: [],
            treemapGroups: [
                ChartTreemapGroup(
                    label: "All",
                    colorSlot: .series0,
                    items: [ChartTreemapItem(label: "Only", detail: "100%", weight: 100, colorSlot: .series0, hatched: false)]
                ),
            ],
            heatmapCells: []
        )
        let hit = try client.hitTestChart(spec: tmSpec, width: 400, height: 300, x: 200, y: 150)
        XCTAssertEqual(hit, ChartSelection(groupIdx: 0, itemIdx: 0))
        XCTAssertNil(try client.hitTestChart(spec: tmSpec, width: 400, height: 300, x: -5, y: -5))

        // 4. Nice-tick axis, formatting, and X tick thinning
        let axis = try client.computeNiceAxis(
            dataMin: 0, dataMax: 84, scale: .linear, format: .percent, maxTicks: 5, forcedMin: nil, forcedMax: nil
        )
        XCTAssertGreaterThanOrEqual(axis.max, 84)
        XCTAssertEqual(try client.formatAxisValue(value: 2048.0, format: .bytes), "2KB")
        let ticks = try client.selectXTickIndices(count: 10, availableWidth: 200, minSlotPx: 60)
        XCTAssertEqual(ticks.first, 0)
        XCTAssertEqual(ticks.last, 9)
    }
}
