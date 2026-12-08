import NativeViewImageSwiftUI
import NativeViewSwiftUI
import SwiftUI

@MainActor
private final class ImageShowcaseCacheHolder: ObservableObject {
    let cache: NvImageCache

    init() {
        self.cache = NvImageCache(
            maxEntries: 32,
            maxBytes: 16 * 1024 * 1024,
            observeSystemPressure: true
        )
    }
}

@MainActor
private struct ImageCanvasTile: View {
    let config: ImageShowcaseConfig
    let size: CGSize
    let fitOverride: FitOption?
    let cornerRadiusOverride: Float?
    @StateObject private var bridge: ImageShowcaseSceneBridge

    private static func makeBridge(
        config: ImageShowcaseConfig,
        size: CGSize,
        fitOverride: FitOption?,
        cornerRadiusOverride: Float?,
        cache: NvImageCache
    ) -> ImageShowcaseSceneBridge {
        try! ImageShowcaseSceneBridge(
            initialConfig: config,
            stageSize: size,
            fitOverride: fitOverride,
            cornerRadiusOverride: cornerRadiusOverride,
            imageCache: cache
        )
    }

    init(
        config: ImageShowcaseConfig,
        size: CGSize,
        fitOverride: FitOption? = nil,
        cornerRadiusOverride: Float? = nil,
        cache: NvImageCache
    ) {
        self.config = config
        self.size = size
        self.fitOverride = fitOverride
        self.cornerRadiusOverride = cornerRadiusOverride
        _bridge = StateObject(
            wrappedValue: Self.makeBridge(
                config: config,
                size: size,
                fitOverride: fitOverride,
                cornerRadiusOverride: cornerRadiusOverride,
                cache: cache
            )
        )
    }

    var body: some View {
        NvSceneCanvasView(controller: bridge.controller)
            .frame(width: size.width, height: size.height)
            .onChange(of: config) { next in
                bridge.update(
                    config: next,
                    stageSize: size,
                    fitOverride: fitOverride,
                    cornerRadiusOverride: cornerRadiusOverride
                )
            }
            .onChange(of: size) { next in
                bridge.update(
                    config: config,
                    stageSize: next,
                    fitOverride: fitOverride,
                    cornerRadiusOverride: cornerRadiusOverride
                )
            }
    }
}

/// Interactive macOS SwiftUI showcase driving `NvImagePaintComponent` + `NvImageCache`.
@MainActor
public struct ImageShowcaseView: View {
    @State private var config: ImageShowcaseConfig
    @StateObject private var cacheHolder = ImageShowcaseCacheHolder()

    public init(initialConfig: ImageShowcaseConfig = ImageShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("nativeview-image · macOS SwiftUI Showcase")
                        .font(.title2.bold())
                    Text(config.altText)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

                VStack(alignment: .leading, spacing: 10) {
                    pickerRow("Preset") {
                        ForEach(ImagePreset.allCases) { p in
                            chip(p.label, selected: config.preset == p) { config.preset = p }
                        }
                    }
                    pickerRow("Fit") {
                        ForEach(FitOption.allCases) { f in
                            chip(f.label, selected: config.fit == f) { config.fit = f }
                        }
                    }
                    pickerRow("Sampling") {
                        ForEach(SamplingOption.allCases) { s in
                            chip(s.label, selected: config.sampling == s) { config.sampling = s }
                        }
                    }
                    pickerRow("Tint") {
                        ForEach(TintOption.allCases) { t in
                            chip(t.label, selected: config.tint == t) { config.tint = t }
                        }
                    }
                    pickerRow("Stage") {
                        ForEach(StageShapeOption.allCases) { s in
                            chip(s.label, selected: config.stage == s) { config.stage = s }
                        }
                        Toggle("Rounded 18px", isOn: $config.rounded)
                            .toggleStyle(.button)
                    }
                }
                .padding(14)
                .background(Color(red: 0.07, green: 0.09, blue: 0.15), in: RoundedRectangle(cornerRadius: 12))

                ZStack {
                    RoundedRectangle(cornerRadius: 12)
                        .fill(Color(red: 0.07, green: 0.09, blue: 0.15))
                        .frame(height: 224)
                    ImageCanvasTile(config: config, size: config.stage.size, cache: cacheHolder.cache)
                        .overlay(
                            RoundedRectangle(cornerRadius: CGFloat(config.cornerRadius))
                                .stroke(Color(red: 0.22, green: 0.74, blue: 0.97), lineWidth: 1.5)
                        )
                }

                HStack(spacing: 10) {
                    ForEach(FitOption.allCases) { fit in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(fit.label)
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(fit == config.fit ? Color.cyan : Color.secondary)
                            ImageCanvasTile(
                                config: config,
                                size: CGSize(width: 128, height: 84),
                                fitOverride: fit,
                                cornerRadiusOverride: 0,
                                cache: cacheHolder.cache
                            )
                        }
                        .padding(8)
                        .background(Color(red: 0.07, green: 0.09, blue: 0.15), in: RoundedRectangle(cornerRadius: 10))
                        .overlay(
                            RoundedRectangle(cornerRadius: 10)
                                .stroke(fit == config.fit ? Color.cyan : Color.white.opacity(0.08), lineWidth: 1)
                        )
                    }
                }
            }
            .padding(20)
        }
        .background(Color(red: 0.04, green: 0.07, blue: 0.13))
        .preferredColorScheme(.dark)
    }

    private func pickerRow<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        HStack(spacing: 8) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
                .frame(width: 66, alignment: .leading)
            content()
            Spacer(minLength: 0)
        }
    }

    private func chip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.borderedProminent)
            .tint(selected ? Color.cyan : Color.white.opacity(0.12))
    }
}
