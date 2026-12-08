import CoreGraphics
import Foundation
import ImageIO
import NativeViewHost
import NativeViewImageApple
import NativeViewMediaFit
import UniformTypeIdentifiers

public enum ImagePreset: UInt32, CaseIterable, Identifiable, Sendable {
    case landscapeBands = 1
    case portraitBars = 2
    case pixelSprite = 3
    case alphaBadge = 4

    public var id: UInt32 { rawValue }

    public var label: String {
        switch self {
        case .landscapeBands: return "Landscape 2:1"
        case .portraitBars: return "Portrait 1:2"
        case .pixelSprite: return "8x8 Sprite"
        case .alphaBadge: return "Alpha Badge"
        }
    }

    public var naturalSize: (width: Int, height: Int) {
        switch self {
        case .landscapeBands: return (64, 32)
        case .portraitBars: return (32, 64)
        case .pixelSprite: return (8, 8)
        case .alphaBadge: return (32, 32)
        }
    }

    public var altSubject: String {
        switch self {
        case .landscapeBands: return "Landscape 2:1 color bands (64x32)"
        case .portraitBars: return "Portrait 1:2 color bars (32x64)"
        case .pixelSprite: return "8x8 pixel-art gem sprite"
        case .alphaBadge: return "Alpha-transparent diamond badge (32x32)"
        }
    }
}

public struct ImagePresetAsset: Sendable {
    public let width: Int
    public let height: Int
    public let pngBytes: [UInt8]
    public let dataUri: String
    public let encodedResource: [UInt8]
    public let uriResource: [UInt8]
}

public enum ImagePresetAssets {
    public static let all: [ImagePreset: ImagePresetAsset] = {
        var map: [ImagePreset: ImagePresetAsset] = [:]
        for preset in ImagePreset.allCases {
            map[preset] = buildAsset(preset)
        }
        return map
    }()

    public static func asset(for preset: ImagePreset) -> ImagePresetAsset {
        all[preset] ?? buildAsset(preset)
    }

    private static func buildAsset(_ preset: ImagePreset) -> ImagePresetAsset {
        let size = preset.naturalSize
        let rgba = generateRgba(preset, width: size.width, height: size.height)
        let png = encodeRgbaPng(width: size.width, height: size.height, pixels: rgba)
        let uri = "data:image/png;base64,\(Data(png).base64EncodedString())"
        return ImagePresetAsset(
            width: size.width,
            height: size.height,
            pngBytes: png,
            dataUri: uri,
            encodedResource: NvImageSource.encoded(png).encode(),
            uriResource: NvImageSource.url(uri).encode()
        )
    }

    private static func generateRgba(_ preset: ImagePreset, width w: Int, height h: Int) -> [UInt8] {
        var out = [UInt8](repeating: 0, count: w * h * 4)
        func put(_ x: Int, _ y: Int, _ r: UInt8, _ g: UInt8, _ b: UInt8, _ a: UInt8) {
            let i = (y * w + x) * 4
            out[i] = r
            out[i + 1] = g
            out[i + 2] = b
            out[i + 3] = a
        }

        switch preset {
        case .landscapeBands:
            for y in 0..<h {
                for x in 0..<w {
                    if x < 8 {
                        put(x, y, 249, 115, 22, 255)
                    } else if x >= w - 8 {
                        put(x, y, 168, 85, 247, 255)
                    } else if y == h / 2 || x == w / 2 {
                        put(x, y, 248, 250, 252, 255)
                    } else if y < h / 2 && x < w / 2 {
                        put(x, y, 16, 185, 129, 255)
                    } else if y < h / 2 {
                        put(x, y, 56, 189, 248, 255)
                    } else if x < w / 2 {
                        put(x, y, 251, 191, 36, 255)
                    } else {
                        put(x, y, 244, 63, 94, 255)
                    }
                }
            }
        case .portraitBars:
            for y in 0..<h {
                for x in 0..<w {
                    if y < 8 {
                        put(x, y, 250, 204, 21, 255)
                    } else if y >= h - 8 {
                        put(x, y, 236, 72, 153, 255)
                    } else {
                        switch (x * 4) / w {
                        case 0: put(x, y, 34, 211, 238, 255)
                        case 1: put(x, y, 99, 102, 241, 255)
                        case 2: put(x, y, 52, 211, 153, 255)
                        default: put(x, y, 251, 146, 60, 255)
                        }
                    }
                }
            }
        case .pixelSprite:
            let grid: [[UInt8]] = [
                [0, 0, 1, 1, 1, 1, 0, 0],
                [0, 1, 2, 2, 3, 3, 1, 0],
                [1, 2, 4, 2, 3, 4, 3, 1],
                [1, 2, 2, 4, 4, 3, 3, 1],
                [1, 3, 3, 4, 4, 2, 2, 1],
                [1, 3, 4, 3, 2, 4, 2, 1],
                [0, 1, 3, 3, 2, 2, 1, 0],
                [0, 0, 1, 1, 1, 1, 0, 0],
            ]
            for y in 0..<8 {
                for x in 0..<8 {
                    switch grid[y][x] {
                    case 1: put(x, y, 30, 41, 59, 255)
                    case 2: put(x, y, 56, 189, 248, 255)
                    case 3: put(x, y, 244, 63, 94, 255)
                    case 4: put(x, y, 250, 204, 21, 255)
                    default: put(x, y, 248, 250, 252, 255)
                    }
                }
            }
        case .alphaBadge:
            let half = w / 2
            for y in 0..<h {
                for x in 0..<w {
                    let dist = abs(x - half) + abs(y - half)
                    if dist <= 6 {
                        put(x, y, 248, 250, 252, 255)
                    } else if dist <= 12 {
                        put(x, y, 226, 232, 240, 255)
                    } else if dist <= 14 {
                        put(x, y, 148, 163, 184, 220)
                    } else {
                        put(x, y, 0, 0, 0, 0)
                    }
                }
            }
        }
        return out
    }

    private static func encodeRgbaPng(width: Int, height: Int, pixels: [UInt8]) -> [UInt8] {
        guard let provider = CGDataProvider(data: Data(pixels) as CFData) else { return [] }
        let bitmapInfo = CGBitmapInfo(
            rawValue: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.last.rawValue
        )
        guard let cg = CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: width * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        ) else { return [] }
        let out = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(
            out, UTType.png.identifier as CFString, 1, nil
        ) else { return [] }
        CGImageDestinationAddImage(dest, cg, nil)
        guard CGImageDestinationFinalize(dest) else { return [] }
        return [UInt8](out as Data)
    }
}

public enum FitOption: UInt32, CaseIterable, Identifiable, Sendable {
    case cover = 0
    case contain = 1
    case fill = 2
    case none_ = 3
    case scaleDown = 4

    public var id: UInt32 { rawValue }

    public var label: String {
        switch self {
        case .cover: return "Cover"
        case .contain: return "Contain"
        case .fill: return "Fill"
        case .none_: return "None"
        case .scaleDown: return "ScaleDown"
        }
    }

    public var fit: NativeViewMediaFit.NvImageFit {
        NativeViewMediaFit.NvImageFit(rawValue: rawValue) ?? .cover
    }
}

public enum SamplingOption: UInt32, CaseIterable, Identifiable, Sendable {
    case auto = 0
    case nearest = 1
    case linear = 2
    case high = 3

    public var id: UInt32 { rawValue }

    public var label: String {
        switch self {
        case .auto: return "Auto"
        case .nearest: return "Nearest"
        case .linear: return "Linear"
        case .high: return "High"
        }
    }
}

public enum TintOption: Int, CaseIterable, Identifiable, Sendable {
    case original = 0
    case cyan = 1
    case amber = 2
    case rose = 3

    public var id: Int { rawValue }

    public var label: String {
        switch self {
        case .original: return "Original"
        case .cyan: return "Cyan"
        case .amber: return "Amber"
        case .rose: return "Rose"
        }
    }

    public var packedRgba: UInt32? {
        switch self {
        case .original: return nil
        case .cyan: return Rgba.pack(56, 189, 248)
        case .amber: return Rgba.pack(251, 191, 36)
        case .rose: return Rgba.pack(244, 63, 94)
        }
    }
}

public enum StageShapeOption: Int, CaseIterable, Identifiable, Sendable {
    case landscape = 0
    case square = 1
    case portrait = 2
    case compact = 3

    public var id: Int { rawValue }

    public var label: String {
        switch self {
        case .landscape: return "240x150"
        case .square: return "180x180"
        case .portrait: return "130x190"
        case .compact: return "48x48"
        }
    }

    public var size: CGSize {
        switch self {
        case .landscape: return CGSize(width: 240, height: 150)
        case .square: return CGSize(width: 180, height: 180)
        case .portrait: return CGSize(width: 130, height: 190)
        case .compact: return CGSize(width: 48, height: 48)
        }
    }
}

public struct ImageShowcaseConfig: Equatable, Sendable {
    public var preset: ImagePreset
    public var fit: FitOption
    public var sampling: SamplingOption
    public var tint: TintOption
    public var stage: StageShapeOption
    public var rounded: Bool

    public init(
        preset: ImagePreset = .landscapeBands,
        fit: FitOption = .contain,
        sampling: SamplingOption = .auto,
        tint: TintOption = .original,
        stage: StageShapeOption = .square,
        rounded: Bool = false
    ) {
        self.preset = preset
        self.fit = fit
        self.sampling = sampling
        self.tint = tint
        self.stage = stage
        self.rounded = rounded
    }

    public var cornerRadius: Float { rounded ? 18.0 : 0.0 }

    public var altText: String {
        "\(preset.altSubject) — \(fit.label) / \(sampling.label) / \(tint.label)"
    }
}

public let imageStageBackdropRgba: UInt32 = Rgba.pack(11, 17, 32)
