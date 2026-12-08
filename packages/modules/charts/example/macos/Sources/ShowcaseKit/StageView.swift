import AppKit
import NativeViewChartsApple
import NativeViewChartsSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.chart` visualizations through
/// `NvChartPaintComponent` (`NativeViewChartsSwiftUI`) and `NvChartView` (`NativeViewChartsApple`).
public struct ChartsShowcaseView: View {
    @State private var config: ChartsShowcaseConfig
    @StateObject private var bridge: ChartsShowcaseSceneBridge

    public init(initialConfig: ChartsShowcaseConfig = ChartsShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: ChartsShowcaseConfig) -> ChartsShowcaseSceneBridge {
        do {
            return try ChartsShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize ChartsShowcaseSceneBridge: \(error)")
        }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerRow
                Text(config.kind.showcaseSubtitle)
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
                Text("NativeView Charts Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 12)
                statusPills
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView Charts Showcase")
                    .font(.title3.weight(.semibold))
                statusPills
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill(config.kind.showcaseLabel, tint: .accentColor)
            statusPill(config.yScale.showcaseLabel, tint: .green)
            statusPill(config.palette.label, tint: .indigo)
            statusPill("\(bridge.metrics.pointCount) pts", tint: .orange)
            statusPill("rev #\(config.revision)", tint: .purple)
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

    @ViewBuilder
    private var liveStage: some View {
        Group {
            switch config.renderMode {
            case .sceneCanvas:
                GeometryReader { geo in
                    NvSceneCanvasView(controller: bridge.controller)
                        .onAppear { bridge.update(config: config, stageSize: geo.size) }
                        .onChange(of: geo.size) { nextSize in
                            bridge.update(config: config, stageSize: nextSize)
                        }
                }
            case .swiftCharts:
                if let model = bridge.decodedModel {
                    NvChartView(model: model) { selection in
                        Task { @MainActor in
                            config.selected = selection
                        }
                    }
                    .padding(12)
                    .background(paletteBackground(model.palette))
                } else {
                    Color.clear
                }
            }
        }
        .frame(height: ChartsShowcaseConfig.defaultStageSize.height)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.16), lineWidth: 1)
        )
    }

    private func paletteBackground(_ palette: NvChartPalette) -> Color {
        Color(
            .sRGB,
            red: Double(palette.bg.r) / 255.0,
            green: Double(palette.bg.g) / 255.0,
            blue: Double(palette.bg.b) / 255.0,
            opacity: Double(palette.bg.a) / 255.0
        )
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Chart Kind")
                    .font(.subheadline.weight(.semibold))
                Picker(
                    "Chart Kind",
                    selection: Binding(
                        get: { config.kind },
                        set: { config.selectKind($0) }
                    )
                ) {
                    ForEach(orderedChartKinds, id: \.self) { kind in
                        Text(kind.showcaseLabel).tag(kind)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }

            Divider()

            HStack(alignment: .top, spacing: 20) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Palette")
                        .font(.subheadline.weight(.semibold))
                    HStack(spacing: 8) {
                        ForEach(ChartPalettePreset.allCases) { preset in
                            paletteButton(preset)
                        }
                    }
                }

                Spacer(minLength: 12)

                VStack(alignment: .leading, spacing: 8) {
                    Text("Y-Axis Scale")
                        .font(.subheadline.weight(.semibold))
                    Picker("Y-Axis Scale", selection: $config.yScale) {
                        Text(NvAxisScale.linear.showcaseLabel).tag(NvAxisScale.linear)
                        Text(NvAxisScale.log10.showcaseLabel).tag(NvAxisScale.log10)
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 150)
                    .disabled(!config.kind.supportsYScale)
                }

                VStack(alignment: .leading, spacing: 8) {
                    Text("Renderer")
                        .font(.subheadline.weight(.semibold))
                    Picker("Renderer", selection: $config.renderMode) {
                        ForEach(ChartRenderMode.allCases) { mode in
                            Text(mode.label).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 200)
                }
            }

            Divider()

            HStack(spacing: 12) {
                Text("\(config.kind.showcaseTitle) (\(bridge.metrics.byteCount) B)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)

                Spacer()

                Button("Reset") {
                    config.resetData()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Button("Update Data") {
                    config.stepData()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func paletteButton(_ preset: ChartPalettePreset) -> some View {
        let selected = config.palette == preset
        return Button {
            config.palette = preset
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(preset.swatchColor)
                    .overlay(Circle().strokeBorder(Color.primary.opacity(0.25), lineWidth: 0.75))
                    .frame(width: 11, height: 11)
                Text(preset.label)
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
