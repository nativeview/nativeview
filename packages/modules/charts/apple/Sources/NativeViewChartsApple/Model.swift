import Foundation
import NativeViewHost

/// Supported chart visualization kinds matching `nativeview_charts::ChartKind`.
public enum NvChartKind: UInt8, Hashable, Sendable, CaseIterable {
    case bar = 0
    case stackedBar = 1
    case line = 2
    case area = 3
    case sparkline = 4
    case treemap = 5
    case heatmap = 6
}

/// Axis numeric scale matching `nativeview_charts::AxisScale`.
public enum NvAxisScale: UInt8, Hashable, Sendable, CaseIterable {
    case linear = 0
    case log10 = 1
}

/// Axis tick label unit formatter matching `nativeview_charts::AxisFormat`.
public enum NvAxisFormat: UInt8, Hashable, Sendable, CaseIterable {
    case auto = 0
    case number = 1
    case percent = 2
    case durationNs = 3
    case bytes = 4
}

/// Treemap tile area weighting strategy matching `nativeview_charts::TreemapWeighting`.
public enum NvTreemapWeighting: UInt8, Hashable, Sendable, CaseIterable {
    case raw = 0
    case sqrt = 1
    case equal = 2
}

/// One data point inside a `NvChartSeries`.
public struct NvChartPoint: Hashable, Sendable {
    public let x: Float
    public let y: Float
    public let label: String

    public init(x: Float, y: Float, label: String = "") {
        self.x = x
        self.y = y
        self.label = label
    }
}

/// One named data series for Bar, StackedBar, Line, Area, and Sparkline charts.
public struct NvChartSeries: Hashable, Sendable {
    public var name: String
    public var colorSlot: NvChartColorSlot
    public var areaFill: Bool
    public var dashed: Bool
    public var points: [NvChartPoint]

    public init(
        name: String,
        colorSlot: NvChartColorSlot,
        areaFill: Bool = false,
        dashed: Bool = false,
        points: [NvChartPoint] = []
    ) {
        self.name = name
        self.colorSlot = colorSlot
        self.areaFill = areaFill
        self.dashed = dashed
        self.points = points
    }
}

/// Budget or threshold reference line along the X (`0`) or Y (`1`) axis.
public struct NvChartReferenceLine: Hashable, Sendable {
    public let axis: UInt32
    public let value: Float
    public let colorSlot: NvChartColorSlot
    public let dashed: Bool
    public let label: String

    public init(
        axis: UInt32,
        value: Float,
        colorSlot: NvChartColorSlot = .threshold,
        dashed: Bool = true,
        label: String = ""
    ) {
        self.axis = axis
        self.value = value
        self.colorSlot = colorSlot
        self.dashed = dashed
        self.label = label
    }
}

/// One leaf tile inside a treemap group.
public struct NvChartTreemapItem: Hashable, Sendable {
    public let label: String
    public let detail: String
    public let weight: Float
    public let colorSlot: NvChartColorSlot
    public let hatched: Bool

    public init(
        label: String,
        detail: String = "",
        weight: Float,
        colorSlot: NvChartColorSlot,
        hatched: Bool = false
    ) {
        self.label = label
        self.detail = detail
        self.weight = weight
        self.colorSlot = colorSlot
        self.hatched = hatched
    }
}

/// One top-level group inside a squarified treemap.
public struct NvChartTreemapGroup: Hashable, Sendable {
    public var label: String
    public var colorSlot: NvChartColorSlot
    public var items: [NvChartTreemapItem]

    public init(label: String, colorSlot: NvChartColorSlot, items: [NvChartTreemapItem] = []) {
        self.label = label
        self.colorSlot = colorSlot
        self.items = items
    }
}

/// One cell in a 2D heatmap / matrix chart.
public struct NvChartHeatmapCell: Hashable, Sendable {
    public let row: UInt32
    public let col: UInt32
    public let value: Float
    public let colorSlot: NvChartColorSlot
    public let label: String

    public init(row: UInt32, col: UInt32, value: Float, colorSlot: NvChartColorSlot, label: String = "") {
        self.row = row
        self.col = col
        self.value = value
        self.colorSlot = colorSlot
        self.label = label
    }
}

/// Decoded `nv.res.chart_spec` flat operation stream (decoded solely through generated `NvChartSpec`).
public struct NvChartSpecModel: Hashable, Sendable {
    public static let axisX: UInt32 = 0
    public static let axisY: UInt32 = 1
    public static let axisXTitle: UInt32 = 2
    public static let axisYTitle: UInt32 = 3

    public static let flagHorizontal: UInt32 = 1 << 0
    public static let flagShowGrid: UInt32 = 1 << 1
    public static let flagShowAxes: UInt32 = 1 << 2
    public static let flagShowLegend: UInt32 = 1 << 3
    public static let flagHasYMin: UInt32 = 1 << 4
    public static let flagHasYMax: UInt32 = 1 << 5
    public static let allFlags: UInt32 =
        flagHorizontal | flagShowGrid | flagShowAxes | flagShowLegend | flagHasYMin | flagHasYMax

    public static let maxChartSeries: UInt32 = 256
    public static let maxTreemapGroups: UInt32 = 256
    public static let maxAxisLabels: UInt32 = 4096
    public static let maxHeatmapDim: UInt32 = 1024
    public static let colorSlotCount: UInt32 = 14

    public static let seriesFlagAreaFill: UInt32 = 1 << 0
    public static let seriesFlagDashed: UInt32 = 1 << 1
    public static let allSeriesFlags: UInt32 = seriesFlagAreaFill | seriesFlagDashed
    public static let refLineFlagDashed: UInt32 = 1 << 0
    public static let allRefLineFlags: UInt32 = refLineFlagDashed
    public static let tileFlagHatched: UInt32 = 1 << 0
    public static let allTileFlags: UInt32 = tileFlagHatched

    public let contentHash: UInt64
    public let kind: NvChartKind
    public let horizontal: Bool
    public let showGrid: Bool
    public let showAxes: Bool
    public let showLegend: Bool
    public let yScale: NvAxisScale
    public let yFormat: NvAxisFormat
    public let weighting: NvTreemapWeighting
    public let yMin: Float?
    public let yMax: Float?
    public let xTitle: String
    public let yTitle: String
    public let xLabels: [String]
    public let yLabels: [String]
    public let series: [NvChartSeries]
    public let referenceLines: [NvChartReferenceLine]
    public let treemapGroups: [NvChartTreemapGroup]
    public let heatmapCells: [NvChartHeatmapCell]

    /// Decodes a validated `nv.res.chart_spec` binary buffer via generated `NvChartSpec`.
    public static func decode(bytes raw: UnsafeRawBufferPointer) -> NvChartSpecModel? {
        guard raw.count >= NvChartSpec.headerSize, (raw.count & 3) == 0 else {
            return nil
        }
        // Verify XXH64 `content_hash` over payload bytes `12..<raw.count` BEFORE streaming/allocating
        // ops (matches Rust `words[3..]`), failing fast on forged/corrupted buffers with zero allocs.
        let expectedHashLo = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 4, as: UInt32.self))
        let expectedHashHi = UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: 8, as: UInt32.self))
        let expectedHash = UInt64(expectedHashLo) | (UInt64(expectedHashHi) << 32)
        let body = UnsafeRawBufferPointer(rebasing: raw[12..<raw.count])
        var hasher = Xxh64Hasher(seed: 0)
        hasher.update(body)
        guard hasher.digest() == expectedHash else { return nil }

        guard NvChartSpec.validate(raw) == nil else { return nil }
        var collector = ChartSpecCollector()
        NvChartSpec.streamValidated(raw, into: &collector)
        guard !collector.failed else { return nil }

        return NvChartSpecModel(
            contentHash: collector.contentHash,
            kind: collector.kind,
            horizontal: collector.horizontal,
            showGrid: collector.showGrid,
            showAxes: collector.showAxes,
            showLegend: collector.showLegend,
            yScale: collector.yScale,
            yFormat: collector.yFormat,
            weighting: collector.weighting,
            yMin: collector.yMin,
            yMax: collector.yMax,
            xTitle: collector.xTitle,
            yTitle: collector.yTitle,
            xLabels: collector.xLabels,
            yLabels: collector.yLabels,
            series: collector.series,
            referenceLines: collector.referenceLines,
            treemapGroups: collector.treemapGroups,
            heatmapCells: collector.heatmapCells
        )
    }

    public static func decode(bytes: [UInt8]) -> NvChartSpecModel? {
        bytes.withUnsafeBytes { decode(bytes: $0) }
    }

    public static func decode(data: Data) -> NvChartSpecModel? {
        data.withUnsafeBytes { decode(bytes: $0) }
    }
}

/// Identifies one selectable chart element: `(groupIdx, itemIdx)` for treemaps or
/// `(row, col)` for heatmaps, matching `nativeview_charts::ChartSelection`.
public struct NvChartSelection: Equatable, Hashable, Sendable {
    public let groupIdx: UInt16
    public let itemIdx: UInt16

    public init(groupIdx: UInt16, itemIdx: UInt16) {
        self.groupIdx = groupIdx
        self.itemIdx = itemIdx
    }

    /// Reads `(selectedGroup, selectedItem)` from a `nv.chart` `TableReader` row,
    /// returning `nil` when either optional index is absent or outside `UInt16`.
    public static func decode(table: TableReader, row: Int) -> NvChartSelection? {
        guard let rawGroup = table.u32(row, NvChartsTables.Chart.selectedGroup),
              let rawItem = table.u32(row, NvChartsTables.Chart.selectedItem),
              let group = UInt16(exactly: rawGroup),
              let item = UInt16(exactly: rawItem)
        else { return nil }
        return NvChartSelection(groupIdx: group, itemIdx: item)
    }
}

/// Complete decoded `nv.chart` table row (`ChartSpec` + `ChartPalette` + `title` + `ariaLabel` + `selected`).
public struct NvChartModel: Hashable, Sendable {
    public let spec: NvChartSpecModel
    public let palette: NvChartPalette
    public let title: String
    public let ariaLabel: String
    public let selected: NvChartSelection?

    public init(
        spec: NvChartSpecModel,
        palette: NvChartPalette = .defaultDark,
        title: String = "",
        ariaLabel: String = "",
        selected: NvChartSelection? = nil
    ) {
        self.spec = spec
        self.palette = palette
        self.title = title
        self.ariaLabel = ariaLabel
        self.selected = selected
    }

    /// Decodes the `nv.chart` row attached to `node` in `reader`, borrowing resource buffers zero-copy.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> Bool) -> Bool
    ) -> NvChartModel? {
        guard let table = reader.table(key: NvChartsTables.Chart.key) else { return nil }
        return decode(reader: reader, table: table, node: node, resourcePayload: resourcePayload)
    }

    /// Decodes the `nv.chart` row of `node` using an already-resolved `TableReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        table: TableReader,
        node: Int,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> Bool) -> Bool
    ) -> NvChartModel? {
        guard table.key == NvChartsTables.Chart.key,
              table.words >= NvChartsTables.Chart.words,
              let row = reader.tableRow(table, forNode: node)
        else { return nil }
        return decode(table: table, row: row, resolveText: { reader.text($0) }, resourcePayload: resourcePayload)
    }

    /// Decodes row `row` from a validated `nv.chart` `TableReader`.
    public static func decode(
        table: TableReader,
        row: Int,
        resolveText: (StrSpan) -> String?,
        resourcePayload: (UInt32, (UnsafeRawBufferPointer) -> Bool) -> Bool
    ) -> NvChartModel? {
        guard table.key == NvChartsTables.Chart.key,
              table.words >= NvChartsTables.Chart.words,
              let specId = table.resource(row, NvChartsTables.Chart.spec),
              specId != 0
        else { return nil }

        var decodedSpec: NvChartSpecModel?
        let specFound = resourcePayload(specId) { raw in
            decodedSpec = NvChartSpecModel.decode(bytes: raw)
            return decodedSpec != nil
        }
        guard specFound, let spec = decodedSpec else { return nil }

        var palette = NvChartPalette.defaultDark
        if let paletteId = table.resource(row, NvChartsTables.Chart.palette), paletteId != 0 {
            var parsedPalette: NvChartPalette?
            let palFound = resourcePayload(paletteId) { raw in
                parsedPalette = NvChartPalette.decode(bytes: raw)
                return parsedPalette != nil
            }
            if palFound, let parsedPalette {
                palette = parsedPalette
            }
        }

        let title = table.str(row, NvChartsTables.Chart.title).flatMap(resolveText) ?? ""
        let ariaLabel = table.str(row, NvChartsTables.Chart.ariaLabel).flatMap(resolveText) ?? ""
        let selected = NvChartSelection.decode(table: table, row: row)
        return NvChartModel(spec: spec, palette: palette, title: title, ariaLabel: ariaLabel, selected: selected)
    }

    /// Convenience `Data`-returning overload for `SceneReader`.
    public static func decode<View: SceneViewABI>(
        reader: SceneReader<View>,
        node: Int,
        resourcePayload: (UInt32) -> Data?
    ) -> NvChartModel? {
        decode(reader: reader, node: node) { rid, consume in
            guard let data = resourcePayload(rid) else { return false }
            return data.withUnsafeBytes(consume)
        }
    }
}

private struct ChartSpecCollector: NvChartSpecSink {
    var failed = false
    var contentHash: UInt64 = 0
    var kind: NvChartKind = .bar
    var horizontal = false
    var showGrid = false
    var showAxes = false
    var showLegend = false
    var yScale: NvAxisScale = .linear
    var yFormat: NvAxisFormat = .auto
    var weighting: NvTreemapWeighting = .sqrt
    var yMin: Float?
    var yMax: Float?
    var xTitle = ""
    var yTitle = ""
    var xLabels: [String] = []
    var yLabels: [String] = []
    var series: [NvChartSeries] = []
    var referenceLines: [NvChartReferenceLine] = []
    var treemapGroups: [NvChartTreemapGroup] = []
    var heatmapCells: [NvChartHeatmapCell] = []

    mutating func onHeader(
        contentHashLo: UInt32,
        contentHashHi: UInt32,
        kind rawKind: UInt32,
        flags: UInt32,
        yScale rawScale: UInt32,
        yFormat rawFormat: UInt32,
        weighting rawWeighting: UInt32,
        yMin rawYMin: Float,
        yMax rawYMax: Float
    ) {
        guard rawKind <= UInt32(UInt8.max),
              let parsedKind = NvChartKind(rawValue: UInt8(rawKind)),
              (flags & ~NvChartSpecModel.allFlags) == 0,
              rawScale <= UInt32(UInt8.max),
              let parsedScale = NvAxisScale(rawValue: UInt8(rawScale)),
              rawFormat <= UInt32(UInt8.max),
              let parsedFormat = NvAxisFormat(rawValue: UInt8(rawFormat)),
              rawWeighting <= UInt32(UInt8.max),
              let parsedWeighting = NvTreemapWeighting(rawValue: UInt8(rawWeighting))
        else {
            failed = true
            return
        }
        contentHash = UInt64(contentHashLo) | (UInt64(contentHashHi) << 32)
        kind = parsedKind
        horizontal = (flags & NvChartSpecModel.flagHorizontal) != 0
        showGrid = (flags & NvChartSpecModel.flagShowGrid) != 0
        showAxes = (flags & NvChartSpecModel.flagShowAxes) != 0
        showLegend = (flags & NvChartSpecModel.flagShowLegend) != 0
        yScale = parsedScale
        yFormat = parsedFormat
        weighting = parsedWeighting
        yMin = (flags & NvChartSpecModel.flagHasYMin) != 0 ? rawYMin : nil
        yMax = (flags & NvChartSpecModel.flagHasYMax) != 0 ? rawYMax : nil
    }

    mutating func onAxisLabel(axis: UInt32, idx: UInt32, label: String) {
        guard !failed else { return }
        guard axis <= NvChartSpecModel.axisYTitle, idx < NvChartSpecModel.maxAxisLabels else {
            failed = true
            return
        }
        switch axis {
        case NvChartSpecModel.axisX:
            Self.setIndexed(&xLabels, index: Int(idx), value: label)
        case NvChartSpecModel.axisY:
            Self.setIndexed(&yLabels, index: Int(idx), value: label)
        case NvChartSpecModel.axisXTitle:
            xTitle = label
        case NvChartSpecModel.axisYTitle:
            yTitle = label
        default:
            failed = true
        }
    }

    mutating func onSeriesMeta(seriesIdx: UInt32, colorSlot: UInt32, flags: UInt32, name: String) {
        guard !failed else { return }
        guard seriesIdx < NvChartSpecModel.maxChartSeries,
              colorSlot < NvChartSpecModel.colorSlotCount,
              (flags & ~NvChartSpecModel.allSeriesFlags) == 0
        else {
            failed = true
            return
        }
        let idx = Int(seriesIdx)
        ensureSeries(idx)
        series[idx].name = name
        series[idx].colorSlot = NvChartColorSlot.fromWire(colorSlot)
        series[idx].areaFill = (flags & NvChartSpecModel.seriesFlagAreaFill) != 0
        series[idx].dashed = (flags & NvChartSpecModel.seriesFlagDashed) != 0
    }

    mutating func onDataPoint(seriesIdx: UInt32, x: Float, y: Float, label: String) {
        guard !failed else { return }
        guard seriesIdx < NvChartSpecModel.maxChartSeries else {
            failed = true
            return
        }
        let idx = Int(seriesIdx)
        ensureSeries(idx)
        series[idx].points.append(NvChartPoint(x: x, y: y, label: label))
    }

    mutating func onReferenceLine(axis: UInt32, value: Float, colorSlot: UInt32, flags: UInt32, label: String) {
        guard !failed else { return }
        guard axis <= NvChartSpecModel.axisY,
              colorSlot < NvChartSpecModel.colorSlotCount,
              (flags & ~NvChartSpecModel.allRefLineFlags) == 0
        else {
            failed = true
            return
        }
        referenceLines.append(NvChartReferenceLine(
            axis: axis,
            value: value,
            colorSlot: NvChartColorSlot.fromWire(colorSlot),
            dashed: (flags & NvChartSpecModel.refLineFlagDashed) != 0,
            label: label
        ))
    }

    mutating func onTreemapGroup(groupIdx: UInt32, colorSlot: UInt32, flags: UInt32, label: String) {
        guard !failed else { return }
        guard groupIdx < NvChartSpecModel.maxTreemapGroups,
              colorSlot < NvChartSpecModel.colorSlotCount,
              flags == 0
        else {
            failed = true
            return
        }
        let idx = Int(groupIdx)
        ensureGroup(idx)
        treemapGroups[idx].label = label
        treemapGroups[idx].colorSlot = NvChartColorSlot.fromWire(colorSlot)
    }

    mutating func onTreemapTile(
        groupIdx: UInt32,
        weight: Float,
        colorSlot: UInt32,
        flags: UInt32,
        label: String,
        detail: String
    ) {
        guard !failed else { return }
        guard groupIdx < NvChartSpecModel.maxTreemapGroups,
              colorSlot < NvChartSpecModel.colorSlotCount,
              (flags & ~NvChartSpecModel.allTileFlags) == 0
        else {
            failed = true
            return
        }
        let idx = Int(groupIdx)
        ensureGroup(idx)
        treemapGroups[idx].items.append(NvChartTreemapItem(
            label: label,
            detail: detail,
            weight: weight,
            colorSlot: NvChartColorSlot.fromWire(colorSlot),
            hatched: (flags & NvChartSpecModel.tileFlagHatched) != 0
        ))
    }

    mutating func onHeatmapCell(row: UInt32, col: UInt32, value: Float, colorSlot: UInt32, flags: UInt32, label: String) {
        guard !failed else { return }
        guard row < NvChartSpecModel.maxHeatmapDim,
              col < NvChartSpecModel.maxHeatmapDim,
              colorSlot < NvChartSpecModel.colorSlotCount,
              flags == 0
        else {
            failed = true
            return
        }
        heatmapCells.append(NvChartHeatmapCell(
            row: row,
            col: col,
            value: value,
            colorSlot: NvChartColorSlot.fromWire(colorSlot),
            label: label
        ))
    }

    private static func setIndexed(_ array: inout [String], index: Int, value: String) {
        guard index >= 0, index < Int(NvChartSpecModel.maxAxisLabels) else { return }
        while array.count <= index {
            array.append("")
        }
        array[index] = value
    }

    private mutating func ensureSeries(_ index: Int) {
        while series.count <= index {
            let next = series.count
            series.append(NvChartSeries(name: "", colorSlot: NvChartColorSlot.series(next)))
        }
    }

    private mutating func ensureGroup(_ index: Int) {
        while treemapGroups.count <= index {
            let next = treemapGroups.count
            treemapGroups.append(NvChartTreemapGroup(label: "", colorSlot: NvChartColorSlot.series(next)))
        }
    }
}
