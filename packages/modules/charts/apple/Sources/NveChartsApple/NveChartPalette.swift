import Foundation
import NveHost

/// Semantic color slot matching `nve_charts::ChartColorSlot`.
public enum NveChartColorSlot: UInt8, Hashable, Sendable, CaseIterable {
    case series0 = 0
    case series1 = 1
    case series2 = 2
    case series3 = 3
    case series4 = 4
    case series5 = 5
    case bg = 6
    case surface = 7
    case grid = 8
    case axis = 9
    case text = 10
    case textMuted = 11
    case focus = 12
    case threshold = 13

    public static func fromWire(_ raw: UInt32) -> NveChartColorSlot {
        guard raw <= UInt32(UInt8.max), let slot = NveChartColorSlot(rawValue: UInt8(raw)) else {
            return .series0
        }
        return slot
    }

    public static func series(_ index: Int) -> NveChartColorSlot {
        NveChartColorSlot(rawValue: UInt8(index % 6)) ?? .series0
    }
}

/// Resolved 14-slot chart palette (`nve.res.chart_palette`, 14 `u32` RGBA words = 56 bytes).
public struct NveChartPalette: Hashable, Sendable {
    public static let wordCount = 14
    public static let byteCount = wordCount * 4

    public let bg: Rgba
    public let surface: Rgba
    public let grid: Rgba
    public let axis: Rgba
    public let text: Rgba
    public let textMuted: Rgba
    public let focus: Rgba
    public let threshold: Rgba
    public let series: [Rgba]

    public init(
        bg: Rgba,
        surface: Rgba,
        grid: Rgba,
        axis: Rgba,
        text: Rgba,
        textMuted: Rgba,
        focus: Rgba,
        threshold: Rgba,
        series: [Rgba]
    ) {
        self.bg = bg
        self.surface = surface
        self.grid = grid
        self.axis = axis
        self.text = text
        self.textMuted = textMuted
        self.focus = focus
        self.threshold = threshold
        if series.count == 6 {
            self.series = series
        } else {
            var padded = Array(series.prefix(6))
            while padded.count < 6 {
                padded.append(Self.defaultDarkSeries[padded.count])
            }
            self.series = padded
        }
    }

    private static let defaultDarkSeries: [Rgba] = [
        Rgba(r: 0x38, g: 0xBD, b: 0xF8, a: 0xFF),
        Rgba(r: 0x34, g: 0xD3, b: 0x99, a: 0xFF),
        Rgba(r: 0xFB, g: 0xBF, b: 0x24, a: 0xFF),
        Rgba(r: 0xA7, g: 0x8B, b: 0xFA, a: 0xFF),
        Rgba(r: 0xFB, g: 0x71, b: 0x85, a: 0xFF),
        Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0xFF),
    ]

    public static let defaultDark = NveChartPalette(
        bg: Rgba(r: 0x09, g: 0x09, b: 0x0B, a: 0xFF),
        surface: Rgba(r: 0x18, g: 0x18, b: 0x1B, a: 0xFF),
        grid: Rgba(r: 0xFA, g: 0xFA, b: 0xFA, a: 0x24),
        axis: Rgba(r: 0x52, g: 0x52, b: 0x5B, a: 0xFF),
        text: Rgba(r: 0xF4, g: 0xF4, b: 0xF5, a: 0xFF),
        textMuted: Rgba(r: 0xA1, g: 0xA1, b: 0xAA, a: 0xFF),
        focus: Rgba(r: 0x38, g: 0xBD, b: 0xF8, a: 0xFF),
        threshold: Rgba(r: 0xF5, g: 0x9E, b: 0x0B, a: 0xFF),
        series: defaultDarkSeries
    )

    public static let defaultLight = NveChartPalette(
        bg: Rgba(r: 0xFF, g: 0xFF, b: 0xFF, a: 0xFF),
        surface: Rgba(r: 0xF4, g: 0xF4, b: 0xF5, a: 0xFF),
        grid: Rgba(r: 0x18, g: 0x18, b: 0x1B, a: 0x1E),
        axis: Rgba(r: 0x71, g: 0x71, b: 0x7A, a: 0xFF),
        text: Rgba(r: 0x18, g: 0x18, b: 0x1B, a: 0xFF),
        textMuted: Rgba(r: 0x52, g: 0x52, b: 0x5B, a: 0xFF),
        focus: Rgba(r: 0x02, g: 0x84, b: 0xC7, a: 0xFF),
        threshold: Rgba(r: 0xB4, g: 0x53, b: 0x09, a: 0xFF),
        series: [
            Rgba(r: 0x02, g: 0x84, b: 0xC7, a: 0xFF),
            Rgba(r: 0x05, g: 0x96, b: 0x69, a: 0xFF),
            Rgba(r: 0xB4, g: 0x53, b: 0x09, a: 0xFF),
            Rgba(r: 0x7C, g: 0x3A, b: 0xED, a: 0xFF),
            Rgba(r: 0xE1, g: 0x1D, b: 0x48, a: 0xFF),
            Rgba(r: 0x47, g: 0x55, b: 0x69, a: 0xFF),
        ]
    )

    /// Resolves `slot` to its concrete `Rgba` color (exact parity with `ChartPalette::color`).
    public func color(_ slot: NveChartColorSlot) -> Rgba {
        switch slot {
        case .series0: return series[0]
        case .series1: return series[1]
        case .series2: return series[2]
        case .series3: return series[3]
        case .series4: return series[4]
        case .series5: return series[5]
        case .bg: return bg
        case .surface: return surface
        case .grid: return grid
        case .axis: return axis
        case .text: return text
        case .textMuted: return textMuted
        case .focus: return focus
        case .threshold: return threshold
        }
    }

    /// Decodes a 56-byte `nve.res.chart_palette` resource in canonical wire order.
    public static func decode(bytes raw: UnsafeRawBufferPointer) -> NveChartPalette? {
        guard raw.count == byteCount else { return nil }
        @inline(__always)
        func word(_ index: Int) -> Rgba {
            Rgba(packed: UInt32(littleEndian: raw.loadUnaligned(fromByteOffset: index * 4, as: UInt32.self)))
        }
        return NveChartPalette(
            bg: word(0),
            surface: word(1),
            grid: word(2),
            axis: word(3),
            text: word(4),
            textMuted: word(5),
            focus: word(6),
            threshold: word(7),
            series: [word(8), word(9), word(10), word(11), word(12), word(13)]
        )
    }

    public static func decode(bytes: [UInt8]) -> NveChartPalette? {
        bytes.withUnsafeBytes { decode(bytes: $0) }
    }

    public static func decode(data: Data) -> NveChartPalette? {
        data.withUnsafeBytes { decode(bytes: $0) }
    }
}
