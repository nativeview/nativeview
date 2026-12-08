import CoreGraphics
import Foundation
import ImageIO
import NativeViewAssetsAppleCore
import UniformTypeIdentifiers

public struct AssetReadOutcome: Sendable, Equatable {
    public let statusRaw: UInt32
    public let statusLabel: String
    public let bytes: Data?
    public let observedSize: UInt64

    public var isOk: Bool { statusRaw == NV_ASSET_OK.rawValue }
}

private final class BytesSink {
    var data: Data?
}

public final class BundleBridge: Sendable {
    public let rootURL: URL
    private let ownsRoot: Bool

    public init(rootURL: URL? = nil) throws {
        if let rootURL {
            self.rootURL = rootURL
            self.ownsRoot = false
        } else {
            let dir = FileManager.default.temporaryDirectory
                .appendingPathComponent("nv_assets_macos_showcase_\(getpid())_\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            self.rootURL = dir
            self.ownsRoot = true
            try Self.populateSampleAssets(in: dir)
        }
    }

    deinit {
        if ownsRoot {
            try? FileManager.default.removeItem(at: rootURL)
        }
    }

    public static func defaultAppleRoot() -> String? {
        let sink = BytesSink()
        let rc = nv_assets_apple_root(
            { ctx, ptr, len in
                guard let ctx else { return }
                let box = Unmanaged<BytesSink>.fromOpaque(ctx).takeUnretainedValue()
                if len == 0 {
                    box.data = Data()
                } else if let ptr {
                    box.data = Data(bytes: ptr, count: len)
                }
            },
            Unmanaged.passUnretained(sink).toOpaque()
        )
        guard rc == Int32(bitPattern: NV_ASSET_OK.rawValue), let data = sink.data else {
            return nil
        }
        return String(decoding: data, as: UTF8.self)
    }

    public func read(uri: String, maxBytes: UInt64 = UInt64(NV_ASSET_DEFAULT_MAX_BYTES)) -> AssetReadOutcome {
        let sink = BytesSink()
        var observedSize: UInt64 = 0
        let rootUtf8 = Array(rootURL.path.utf8)
        let uriUtf8 = Array(uri.utf8)
        let rc = rootUtf8.withUnsafeBufferPointer { rootBuf in
            uriUtf8.withUnsafeBufferPointer { uriBuf in
                let rootPtr = rootBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: rootBuf.count) { $0 }
                let uriPtr = uriBuf.baseAddress?.withMemoryRebound(to: CChar.self, capacity: uriBuf.count) { $0 }
                let empty: CChar = 0
                return withUnsafePointer(to: empty) { emptyPtr in
                    nv_assets_apple_read(
                        rootPtr ?? emptyPtr,
                        rootBuf.count,
                        uriPtr ?? emptyPtr,
                        uriBuf.count,
                        maxBytes,
                        &observedSize,
                        { ctx, ptr, len in
                            guard let ctx else { return }
                            let box = Unmanaged<BytesSink>.fromOpaque(ctx).takeUnretainedValue()
                            if len == 0 {
                                box.data = Data()
                            } else if let ptr {
                                box.data = Data(bytes: ptr, count: len)
                            }
                        },
                        Unmanaged.passUnretained(sink).toOpaque()
                    )
                }
            }
        }
        let raw = UInt32(bitPattern: rc)
        return AssetReadOutcome(
            statusRaw: raw,
            statusLabel: Self.label(for: raw),
            bytes: sink.data,
            observedSize: observedSize
        )
    }

    public static func label(for raw: UInt32) -> String {
        switch NvAssetStatus(rawValue: raw) {
        case NV_ASSET_OK: return "NV_ASSET_OK"
        case NV_ASSET_NOT_HANDLED: return "NV_ASSET_NOT_HANDLED"
        case NV_ASSET_INVALID_URI: return "NV_ASSET_INVALID_URI"
        case NV_ASSET_INVALID_ENCODING: return "NV_ASSET_INVALID_ENCODING"
        case NV_ASSET_PATH_TRAVERSAL: return "NV_ASSET_PATH_TRAVERSAL"
        case NV_ASSET_NOT_FOUND: return "NV_ASSET_NOT_FOUND"
        case NV_ASSET_NOT_REGULAR_FILE: return "NV_ASSET_NOT_REGULAR_FILE"
        case NV_ASSET_TOO_LARGE: return "NV_ASSET_TOO_LARGE"
        case NV_ASSET_IO: return "NV_ASSET_IO"
        default: return "NV_ASSET_STATUS_\(raw)"
        }
    }

    private static func populateSampleAssets(in root: URL) throws {
        try makeGradientPng(width: 96, height: 64, top: (14, 116, 144), bottom: (30, 58, 138))
            .write(to: root.appendingPathComponent("ocean.png"))
        try makeGradientPng(width: 96, height: 64, top: (245, 158, 11), bottom: (180, 83, 9))
            .write(to: root.appendingPathComponent("amber tile.png"))
        let manifest = """
        {
          "bundle": "nv-assets-macos-showcase",
          "scheme": "asset://",
          "entries": ["ocean.png", "amber tile.png", "manifest.json"]
        }
        """
        try Data(manifest.utf8).write(to: root.appendingPathComponent("manifest.json"))
        try Data(repeating: 0x5A, count: 4096).write(to: root.appendingPathComponent("oversized.bin"))
    }

    private static func makeGradientPng(
        width: Int,
        height: Int,
        top: (UInt8, UInt8, UInt8),
        bottom: (UInt8, UInt8, UInt8)
    ) throws -> Data {
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        for y in 0..<height {
            let t = Double(y) / Double(max(1, height - 1))
            let r = UInt8((Double(top.0) * (1.0 - t) + Double(bottom.0) * t).rounded())
            let g = UInt8((Double(top.1) * (1.0 - t) + Double(bottom.1) * t).rounded())
            let b = UInt8((Double(top.2) * (1.0 - t) + Double(bottom.2) * t).rounded())
            for x in 0..<width {
                let checker: UInt8 = ((x / 8 + y / 8) % 2 == 0) ? 18 : 0
                let idx = (y * width + x) * 4
                pixels[idx] = r &+ min(checker, 255 - r)
                pixels[idx + 1] = g &+ min(checker, 255 - g)
                pixels[idx + 2] = b &+ min(checker, 255 - b)
                pixels[idx + 3] = 255
            }
        }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let provider = CGDataProvider(data: Data(pixels) as CFData),
              let cgImage = CGImage(
                  width: width,
                  height: height,
                  bitsPerComponent: 8,
                  bitsPerPixel: 32,
                  bytesPerRow: width * 4,
                  space: colorSpace,
                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
                  provider: provider,
                  decode: nil,
                  shouldInterpolate: false,
                  intent: .defaultIntent
              )
        else {
            throw NSError(domain: "AssetsShowcase", code: 1, userInfo: [NSLocalizedDescriptionKey: "CGImage init failed"])
        }
        let mutable = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(mutable, UTType.png.identifier as CFString, 1, nil) else {
            throw NSError(domain: "AssetsShowcase", code: 2, userInfo: [NSLocalizedDescriptionKey: "PNG dest init failed"])
        }
        CGImageDestinationAddImage(dest, cgImage, nil)
        guard CGImageDestinationFinalize(dest) else {
            throw NSError(domain: "AssetsShowcase", code: 3, userInfo: [NSLocalizedDescriptionKey: "PNG encode failed"])
        }
        return mutable as Data
    }
}
