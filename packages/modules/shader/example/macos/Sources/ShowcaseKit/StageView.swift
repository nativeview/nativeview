import NativeViewShaderApple
import NativeViewShaderSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase driving `NvShaderSwiftUIPaintComponent` and
/// `NvShaderMetalRenderer` across all 5 built-in presets plus a custom MSL fragment shader.
public struct ShaderShowcaseView: View {
    @State private var config: ShaderShowcaseConfig
    @StateObject private var bridge: ShaderShowcaseSceneBridge

    public init(initialConfig: ShaderShowcaseConfig = ShaderShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: ShaderShowcaseConfig) -> ShaderShowcaseSceneBridge {
        do {
            return try ShaderShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize ShaderShowcaseSceneBridge: \(error)")
        }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerRow
                Text(
                    "Live NvShaderSwiftUIPaintComponent rendering via NvShaderMetalRenderer inside NvSceneCanvasView."
                )
                .font(.caption)
                .foregroundStyle(.secondary)

                liveStage
                modeSelector
                controlsPanel
                diagnosticsPanel
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .onChange(of: config) { next in
            bridge.update(config: next)
        }
        .task(id: config.isRunning) {
            guard config.isRunning else { return }
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 33_000_000)
                if Task.isCancelled { break }
                bridge.requestAnimationTick()
            }
        }
    }

    private var headerRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 8) {
                Text("NativeView Shader Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                Spacer(minLength: 12)
                statusPills
                    .fixedSize(horizontal: true, vertical: false)
            }

            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView Shader Showcase")
                    .font(.title3.weight(.semibold))
                ScrollView(.horizontal, showsIndicators: false) {
                    statusPills
                }
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill(config.mode.label, tint: .accentColor)
            statusPill(config.palette.label, tint: .indigo)
            statusPill(String(format: "t=%.2fs", config.sanitizedTimeS), tint: .cyan)
            statusPill(
                bridge.isMetalAvailable ? "Metal GPU" : "CPU Fallback",
                tint: bridge.isMetalAvailable ? .green : .orange
            )
        }
    }

    private func statusPill(_ label: String, tint: Color) -> some View {
        Text(label)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(tint.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
    }

    private var liveStage: some View {
        GeometryReader { geo in
            NvSceneCanvasView(controller: bridge.controller)
                .environment(\.colorScheme, .dark)
                .onAppear { bridge.update(config: config, stageSize: geo.size) }
                .onChange(of: geo.size) { nextSize in
                    bridge.update(config: config, stageSize: nextSize)
                }
        }
        .frame(height: ShaderShowcaseConfig.stageSize.height)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
        )
    }

    private var modeSelector: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Shader Modes (5 Presets + Custom MSL)")
                    .font(.subheadline.weight(.semibold))
                Spacer()
                Button("Next Mode") {
                    config.mode = config.mode.next
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 100), spacing: 8)], spacing: 8) {
                ForEach(ShaderShowcaseMode.allCases) { item in
                    let selected = config.mode == item
                    Button {
                        config.mode = item
                    } label: {
                        VStack(spacing: 2) {
                            Text(item.label)
                                .font(.caption.weight(.semibold))
                            Text(item == .customPlasma ? "MSL" : "Built-in")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                        .background(
                            selected ? Color.accentColor.opacity(0.22) : Color.secondary.opacity(0.10),
                            in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 10, style: .continuous)
                                .strokeBorder(
                                    selected ? Color.accentColor : Color.primary.opacity(0.15),
                                    lineWidth: selected ? 2 : 1
                                )
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Palette")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Button("Cycle Palette") {
                        config.palette = config.palette.next
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }

                HStack(spacing: 8) {
                    ForEach(ShaderShowcasePalette.allCases) { palette in
                        let selected = config.palette == palette
                        Button {
                            config.palette = palette
                        } label: {
                            HStack(spacing: 6) {
                                HStack(spacing: 2) {
                                    ForEach(Array(palette.swatchColors.enumerated()), id: \.offset) { _, swatch in
                                        Circle()
                                            .fill(swatch)
                                            .frame(width: 9, height: 9)
                                    }
                                }
                                Text(palette.label)
                                    .font(.caption.weight(.medium))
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
            }

            Divider()

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Time & Animation")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(String(format: "iTime = %.2fs", config.sanitizedTimeS))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }

                HStack(spacing: 8) {
                    Button("Step +0.25s") {
                        config.stepTime(by: 0.25)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button("Reset Time") {
                        config.resetTime()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button(config.animate ? "Animate: On" : "Animate: Off") {
                        config.toggleAnimate()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(config.animate ? .accentColor : .secondary)
                    .controlSize(.small)

                    Button(config.paused ? "Resume" : "Pause") {
                        config.togglePause()
                    }
                    .buttonStyle(.bordered)
                    .disabled(!config.animate)
                    .controlSize(.small)
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Uniform Intensity")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(String(format: "%.2f", config.sanitizedIntensity))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { Double(config.sanitizedIntensity) },
                        set: { config.intensity = Float($0) }
                    ),
                    in: 0.1...1.5,
                    step: 0.05
                )
            }

            Divider()

            HStack(spacing: 16) {
                Toggle("Clip to Rounded Bounds", isOn: $config.clipToBounds)
                    .toggleStyle(.switch)
                    .controlSize(.small)

                Spacer()

                Picker("Corner Curve", selection: $config.cornerCurve) {
                    ForEach(ShowcaseCornerCurve.allCases) { curve in
                        Text(curve.label).tag(curve)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 180)
                .disabled(!config.clipToBounds)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var diagnosticsPanel: some View {
        let diag = bridge.diagnostics
        let items = config.uniformReadout
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("Metal Capability & Uniform Readout")
                    .font(.subheadline.weight(.semibold))
                Spacer()
                Text(config.mode.fullName)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            HStack(spacing: 16) {
                metricCell(title: "Backend", value: bridge.isMetalAvailable ? "Metal GPU" : "CPU Ref")
                metricCell(title: "GPU Renders", value: "\(diag.gpuRenders)")
                metricCell(title: "Pipelines", value: "\(diag.cachedPipelines)")
                metricCell(title: "Pooled Tex", value: "\(diag.pooledTextures)")
                metricCell(title: "Frame Cache", value: "\(diag.cachedFrameCount)")
            }

            Divider()

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], spacing: 6) {
                ForEach(items) { item in
                    HStack {
                        Text(item.name)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text(item.value)
                            .font(.caption.monospacedDigit().weight(.medium))
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func metricCell(title: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.caption2)
                .foregroundStyle(.secondary)
            Text(value)
                .font(.caption.monospacedDigit().weight(.semibold))
        }
    }
}
