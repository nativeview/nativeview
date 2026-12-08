import NativeViewSwiftUI
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import SwiftUI

public struct TextInputShowcaseView: View {
    @State private var config = TextInputShowcaseConfig()
    @StateObject private var bridge: TextInputSceneBridge

    public init() {
        let initial = TextInputShowcaseConfig()
        _config = State(initialValue: initial)
        _bridge = StateObject(wrappedValue: try! TextInputSceneBridge(config: initial))
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("NativeView TextInput — macOS SwiftUI Showcase")
                .font(.title3.bold())

            HStack(spacing: 8) {
                ForEach(FieldPreset.allCases) { preset in
                    Button(preset.label) {
                        config.applyPreset(preset)
                        syncBridge()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(config.preset == preset ? .accentColor : .secondary.opacity(0.3))
                }
            }

            HStack(spacing: 12) {
                Toggle("Secure", isOn: Binding(
                    get: { config.secure },
                    set: { on in
                        config.secure = on
                        config.inputKind = on ? .password : .text
                        syncBridge()
                    }
                ))
                Toggle("Multiline", isOn: Binding(
                    get: { config.multiline },
                    set: { on in
                        config.multiline = on
                        syncBridge()
                    }
                ))
                Toggle("Read Only", isOn: Binding(
                    get: { config.readOnly },
                    set: { on in
                        config.readOnly = on
                        syncBridge()
                    }
                ))
                Toggle("Styled Spans", isOn: Binding(
                    get: { config.enableSpans },
                    set: { on in
                        config.enableSpans = on
                        syncBridge()
                    }
                ))
                Spacer()
                Button("Reset (value_gen++)") {
                    config.resetValue()
                    syncBridge()
                }
                Button("Clear") {
                    config.clearValue()
                    syncBridge()
                }
            }
            .toggleStyle(.checkbox)

            NvSceneCanvasView(controller: bridge.controller)
                .frame(width: 520, height: config.effectiveMultiline ? 124 : 52)
                .clipShape(RoundedRectangle(cornerRadius: 8))

            Text(
                "Mode: \(config.effectiveModeLabel) | " +
                "Changes: \(bridge.changeCount) | " +
                "Submits: \(bridge.submitCount) | " +
                "value_gen: \(config.valueGen) | " +
                "Last submit: \"\(bridge.lastSubmitted)\""
            )
            .font(.footnote.monospaced())
            .foregroundStyle(.secondary)

            Spacer()
        }
        .padding(20)
        .frame(minWidth: 680, minHeight: 340)
    }

    private func syncBridge() {
        let size = CGSize(width: 520, height: config.effectiveMultiline ? 124 : 52)
        bridge.apply(config: config, stageSize: size)
    }
}
