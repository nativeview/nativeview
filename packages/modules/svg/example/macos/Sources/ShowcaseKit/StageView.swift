import AppKit
import NativeViewSvgApple
import NativeViewSvgSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.svg` scenes through
/// `NvSvgPaintComponent` (`NativeViewSvgSwiftUI`) and `NativeViewSvgAppleCore` (CoreGraphics).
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
            statusPill(config.scene.label, tint: .accentColor)
            statusPill("\(bridge.metrics.shapeCount) shapes", tint: .green)
            statusPill(config.isRtl ? "RTL" : "LTR", tint: config.isRtl ? .orange : .indigo)
            statusPill(config.tint.label, tint: .secondary)
        }
    }

    private func statusPill(_ label: String, tint: Color) -> some View {
        Text(label)
            .font(.caption.weight(.medium).monospacedDigit())
            .lineLimit(1)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(tint.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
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
                        tintButton(tint)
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

    private func tintButton(_ tint: ShowcaseTint) -> some View {
        let selected = config.tint == tint
        return Button {
            config.tint = tint
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(tint.swatchColor)
                    .frame(width: 11, height: 11)
                Text(tint.label)
                    .font(.caption)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(
                selected ? Color.accentColor.opacity(0.22) : Color.secondary.opacity(0.12),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(selected ? Color.accentColor : Color.clear, lineWidth: 1.5)
            )
        }
        .buttonStyle(.plain)
    }
}
