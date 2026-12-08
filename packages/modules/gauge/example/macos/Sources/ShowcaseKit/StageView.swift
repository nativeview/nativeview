import AppKit
import NativeViewGaugeApple
import NativeViewGaugeSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.gauge` controls through
/// `NvGaugePaintComponent` (`NativeViewGaugeSwiftUI`) and `NvGaugeView` (`NativeViewGaugeApple`).
public struct GaugeShowcaseView: View {
    @State private var config: GaugeShowcaseConfig
    @StateObject private var bridge: GaugeShowcaseSceneBridge

    public init(initialConfig: GaugeShowcaseConfig = GaugeShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: GaugeShowcaseConfig) -> GaugeShowcaseSceneBridge {
        do {
            return try GaugeShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize GaugeShowcaseSceneBridge: \(error)")
        }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerRow
                Text(config.style.showcaseSubtitle)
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
                Text("NativeView Gauge Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 12)
                statusPills
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView Gauge Showcase")
                    .font(.title3.weight(.semibold))
                statusPills
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill(config.style.showcaseLabel, tint: .accentColor)
            statusPill(config.range.formatValue(for: config.step), tint: .green)
            statusPill(config.range.label, tint: .indigo)
            statusPill(config.tint.label, tint: .orange)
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
            case .swiftUIGauge:
                ZStack {
                    Color(.sRGB, red: 15 / 255, green: 23 / 255, blue: 42 / 255, opacity: 1)
                    VStack(spacing: 12) {
                        Text(config.range.metricLabel)
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(.white.opacity(0.8))
                        NvGaugeView(
                            model: config.model,
                            density: config.style == .linearCapacity ? .standard : .accessory
                        )
                        .tint(config.tint.rgba == nil ? config.tint.swatchColor : nil)
                        .foregroundStyle(config.tint.swatchColor)
                        .frame(maxWidth: config.style.isCircular ? 140 : 380)
                    }
                    .padding(24)
                }
            }
        }
        .frame(height: GaugeShowcaseConfig.defaultStageSize.height)
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.primary.opacity(0.16), lineWidth: 1)
        )
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Gauge Style")
                    .font(.subheadline.weight(.semibold))
                Picker("Gauge Style", selection: $config.style) {
                    ForEach(orderedGaugeStyles, id: \.self) { style in
                        Text(style.showcaseLabel).tag(style)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }

            Divider()

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Value Step")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text("\(config.range.formatValue(for: config.step)) (\(Int((config.normalizedFraction * 100).rounded()))%)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                HStack(spacing: 8) {
                    ForEach(GaugeStep.allCases) { step in
                        Button(step.label) {
                            config.step = step
                        }
                        .buttonStyle(.bordered)
                        .tint(config.step == step ? .accentColor : .secondary)
                        .controlSize(.small)
                    }
                    Spacer()
                    Button("Step +25%") {
                        config.stepForward()
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                }
            }

            Divider()

            HStack(alignment: .top, spacing: 20) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Tint")
                        .font(.subheadline.weight(.semibold))
                    HStack(spacing: 8) {
                        ForEach(GaugeTintPreset.allCases) { preset in
                            tintButton(preset)
                        }
                    }
                }

                Spacer(minLength: 12)

                VStack(alignment: .leading, spacing: 8) {
                    Text("Range")
                        .font(.subheadline.weight(.semibold))
                    Picker("Range", selection: $config.range) {
                        ForEach(GaugeRangePreset.allCases) { range in
                            Text(range.label).tag(range)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .frame(width: 210)
                }
            }

            Divider()

            HStack(spacing: 12) {
                Text("gen \(bridge.generation)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)

                Spacer()

                Picker("Renderer", selection: $config.renderMode) {
                    ForEach(GaugeRenderMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 220)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func tintButton(_ preset: GaugeTintPreset) -> some View {
        let selected = config.tint == preset
        return Button {
            config.tint = preset
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(preset.swatchColor)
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
