import AppKit
import NativeViewCanvasApple
import NativeViewCanvasSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.canvas` scenes through
/// `NvCanvasPaintComponent` (`NativeViewCanvasSwiftUI`) and `NativeViewCanvasAppleCore` (CoreGraphics).
public struct CanvasShowcaseView: View {
    @State private var config: CanvasShowcaseConfig
    @StateObject private var bridge: CanvasShowcaseSceneBridge

    public init(initialConfig: CanvasShowcaseConfig = CanvasShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: CanvasShowcaseConfig) -> CanvasShowcaseSceneBridge {
        do {
            return try CanvasShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize CanvasShowcaseSceneBridge: \(error)")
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
        .task(id: config.animating) {
            guard config.animating else { return }
            while !Task.isCancelled {
                do {
                    try await Task.sleep(nanoseconds: 250_000_000)
                } catch {
                    return
                }
                guard !Task.isCancelled else { return }
                config.stepFrame()
            }
        }
    }

    private var headerRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 8) {
                Text("NativeView Canvas Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 12)
                statusPills
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView Canvas Showcase")
                    .font(.title3.weight(.semibold))
                statusPills
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill(config.scene.label, tint: .accentColor)
            statusPill("\(bridge.metrics.opCount) ops", tint: .green)
            statusPill("\(bridge.metrics.byteCount) B", tint: .indigo)
            statusPill("gen \(bridge.generation)", tint: .orange)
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
        .frame(height: CanvasShowcaseConfig.defaultStageSize.height)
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
                Picker("Scene", selection: $config.scene) {
                    ForEach(ShowcaseScene.allCases) { scene in
                        Text(scene.label).tag(scene)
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
                        ForEach(ShowcasePalette.allCases) { palette in
                            paletteButton(palette)
                        }
                    }
                }

                Spacer(minLength: 12)

                VStack(alignment: .leading, spacing: 8) {
                    Text("Zoom")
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
            }

            Divider()

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Wash Opacity")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text("\(Int((config.clampedWashOpacity * 100).rounded()))%")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { Double(config.clampedWashOpacity) },
                        set: { config.washOpacity = Float($0) }
                    ),
                    in: 0.05 ... 0.95
                )
            }

            HStack(spacing: 12) {
                Toggle("Clip Mask", isOn: $config.clipEnabled)
                    .toggleStyle(.switch)

                Toggle("Animate", isOn: $config.animating)
                    .toggleStyle(.switch)

                Spacer()

                Text("Phase #\(config.phaseStep)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)

                Button("Step Frame (+1)") {
                    config.stepFrame()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func paletteButton(_ palette: ShowcasePalette) -> some View {
        let selected = config.palette == palette
        return Button {
            config.palette = palette
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(palette.swatchColor)
                    .frame(width: 11, height: 11)
                Text(palette.label)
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
