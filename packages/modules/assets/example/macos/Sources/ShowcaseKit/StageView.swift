import AppKit
import SwiftUI

public struct StageView: View {
    @ObservedObject public var model: ShowcaseModel

    public init(model: ShowcaseModel) {
        self.model = model
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("NativeView Assets — Apple Core Showcase")
                .font(.title2.bold())
            Text("Exercises nv_assets_apple_read containment, percent-decoding, byte caps, and PNG decoding.")
                .font(.callout)
                .foregroundStyle(.secondary)

            let validPresets: [AssetPreset] = [.oceanPng, .amberTileEncoded, .manifestJson]
            let blockedPresets: [AssetPreset] = [.traversalBlocked, .backslashBlocked, .httpSchemeRejected, .byteCapExceeded]
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    ForEach(validPresets) { preset in
                        Button(preset.title) { model.select(preset) }
                            .buttonStyle(.borderedProminent)
                            .tint(model.selected == preset ? .accentColor : .gray)
                    }
                }
                HStack(spacing: 8) {
                    ForEach(blockedPresets) { preset in
                        Button(preset.title) { model.select(preset) }
                            .buttonStyle(.borderedProminent)
                            .tint(model.selected == preset ? .accentColor : .gray)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("URI:")
                        .fontWeight(.semibold)
                    Text(model.selected.uri)
                        .font(.system(.body, design: .monospaced))
                    Spacer()
                    Text(model.outcome.statusLabel)
                        .font(.system(.caption, design: .monospaced).bold())
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(model.outcome.isOk ? Color.green.opacity(0.2) : Color.red.opacity(0.2))
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                }

                if let image = model.decodedImage {
                    Image(nsImage: image)
                        .resizable()
                        .interpolation(.none)
                        .scaledToFit()
                        .frame(maxWidth: 288, maxHeight: 192)
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                } else if let text = model.decodedText {
                    Text(text)
                        .font(.system(.caption, design: .monospaced))
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color.secondary.opacity(0.12))
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                } else {
                    Text("Blocked or unread — observed size: \(model.outcome.observedSize) B")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .padding(10)
                }
            }
            .padding(14)
            .background(Color(nsColor: .controlBackgroundColor))
            .clipShape(RoundedRectangle(cornerRadius: 10))
        }
        .padding(18)
        .frame(minWidth: 760, minHeight: 420, alignment: .topLeading)
    }
}
