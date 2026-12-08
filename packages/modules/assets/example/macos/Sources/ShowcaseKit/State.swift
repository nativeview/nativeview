import AppKit
import Foundation
import NativeViewAssetsAppleCore

public enum AssetPreset: String, CaseIterable, Identifiable, Sendable {
    case oceanPng
    case amberTileEncoded
    case manifestJson
    case traversalBlocked
    case backslashBlocked
    case httpSchemeRejected
    case byteCapExceeded

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .oceanPng: return "Ocean PNG"
        case .amberTileEncoded: return "Percent-Encoded Space"
        case .manifestJson: return "Manifest JSON"
        case .traversalBlocked: return "Traversal (..)"
        case .backslashBlocked: return "Backslash (\\)"
        case .httpSchemeRejected: return "Non-asset Scheme"
        case .byteCapExceeded: return "Byte Cap Exceeded"
        }
    }

    public var uri: String {
        switch self {
        case .oceanPng: return "asset://ocean.png"
        case .amberTileEncoded: return "asset://amber%20tile.png"
        case .manifestJson: return "asset://manifest.json"
        case .traversalBlocked: return "asset://../secret.txt"
        case .backslashBlocked: return "asset://dir\\file.png"
        case .httpSchemeRejected: return "https://example.com/blocked.png"
        case .byteCapExceeded: return "asset://oversized.bin"
        }
    }

    public var maxBytes: UInt64 {
        switch self {
        case .byteCapExceeded: return 512
        default: return UInt64(NV_ASSET_DEFAULT_MAX_BYTES)
        }
    }
}

@MainActor
public final class ShowcaseModel: ObservableObject {
    public let bridge: BundleBridge
    @Published public private(set) var selected: AssetPreset = .oceanPng
    @Published public private(set) var outcome: AssetReadOutcome
    @Published public private(set) var decodedImage: NSImage?
    @Published public private(set) var decodedText: String?

    public init(bridge: BundleBridge) {
        self.bridge = bridge
        let initial = bridge.read(uri: AssetPreset.oceanPng.uri, maxBytes: AssetPreset.oceanPng.maxBytes)
        self.outcome = initial
        self.decodedImage = initial.bytes.flatMap(NSImage.init(data:))
        self.decodedText = nil
    }

    public func select(_ preset: AssetPreset) {
        selected = preset
        let result = bridge.read(uri: preset.uri, maxBytes: preset.maxBytes)
        outcome = result
        if result.isOk, let data = result.bytes {
            if preset == .manifestJson {
                decodedImage = nil
                decodedText = String(decoding: data, as: UTF8.self)
            } else {
                decodedImage = NSImage(data: data)
                decodedText = nil
            }
        } else {
            decodedImage = nil
            decodedText = nil
        }
    }
}
