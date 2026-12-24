import AppKit
import NativeViewShowcase
import NativeViewSvgApple
import NativeViewSvgWatchOS
import NativeViewWatchOS
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.svg` scenes through
/// `NvSvgPaintComponent` (`NativeViewSvgWatchOS`) and `NativeViewSvgAppleCore` (CoreGraphics).
public struct SvgShowcaseView: View {
    @State private var config: SvgShowcaseConfig
    @StateObject private var bridge: SvgShowcaseSceneBridge

    public init(initialConfig: SvgShowcaseConfig = SvgShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: SvgShowcaseConfig) -> SvgShowcaseSceneBridge {
        do {
            return try SvgShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize SvgShowcaseSceneBridge: \(error)")
        }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerRow
                Text(config.scene.subtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)

                liveStage
                controlsPanel
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .onChange(of: config) { next in
            bridge.update(config: next)
        }
    }

    private var headerRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 8) {
                Text("NativeView SVG Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 12)
                statusPills
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView SVG Showcase")
                    .font(.title3.weight(.semibold))
                statusPills
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            StatusPill(config.scene.label, tint: .accentColor)
            StatusPill("\(bridge.metrics.shapeCount) shapes", tint: .green)
            StatusPill(config.isRtl ? "RTL" : "LTR", tint: config.isRtl ? .orange : .indigo)
            StatusPill(config.tint.label, tint: .secondary)
        }
    }

    private var liveStage: some View {
        GeometryReader { geo in
            NvSceneCanvasView(controller: bridge.controller)
                .onAppear { bridge.update(config: config, stageSize: geo.size) }
                .onChange(of: geo.size) { nextSize in
                    bridge.update(config: config, stageSize: nextSize)
                }
        }
        .frame(height: SvgShowcaseConfig.defaultStageSize.height)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.16), lineWidth: 1)
        )
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Scene")
                    .font(.subheadline.weight(.semibold))
                Picker(
                    "Scene",
                    selection: Binding(
                        get: { config.scene },
                        set: { config.selectScene($0) }
                    )
                ) {
                    ForEach(ShowcaseScene.allCases) { scene in
                        Text(scene.label).tag(scene)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }

            Divider()

            VStack(alignment: .leading, spacing: 8) {
                Text("Tint (currentColor)")
                    .font(.subheadline.weight(.semibold))
                HStack(spacing: 8) {
                    ForEach(ShowcaseTint.allCases) { tint in
                        SwatchButton(tint.label, color: tint.swatchColor, selected: config.tint == tint) { config.tint = tint }
                    }
                }
            }

            Divider()

            HStack(alignment: .top, spacing: 20) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("ViewBox Zoom")
                        .font(.subheadline.weight(.semibold))
                    Picker("Zoom", selection: $config.zoom) {
                        ForEach(ShowcaseZoom.allCases) { zoom in
                            Text(zoom.label).tag(zoom)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 190)
                }

                Spacer(minLength: 12)

                VStack(alignment: .leading, spacing: 8) {
                    Text("Container Fit")
                        .font(.subheadline.weight(.semibold))
                    Picker("Container Fit", selection: $config.fitMode) {
                        ForEach(ShowcaseFitMode.allCases) { mode in
                            Text(mode.label).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 300)
                }
            }

            Divider()

            HStack(spacing: 16) {
                Toggle("RTL Direction", isOn: $config.isRtl)
                    .toggleStyle(.switch)
                Toggle("Mirror Directional", isOn: $config.mirrorDirectional)
                    .toggleStyle(.switch)
                Spacer()
                Text("\(bridge.metrics.opCount) ops · \(bridge.metrics.byteCount) B")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

}
