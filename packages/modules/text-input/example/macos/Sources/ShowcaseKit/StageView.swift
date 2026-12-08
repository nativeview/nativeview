import NativeViewSwiftUI
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI
import SwiftUI

public struct TextInputShowcaseView: View {
    @StateObject private var bridge: TextInputSceneBridge

    public init() {
        _bridge = StateObject(wrappedValue: try! TextInputSceneBridge(config: TextInputShowcaseConfig()))
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("NativeView TextInput — macOS SwiftUI Showcase")
                .font(.title3.bold())

            HStack(spacing: 8) {
                ForEach(FieldPreset.allCases) { preset in
                    Button(preset.label) {
                        bridge.selectPreset(preset)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(bridge.config.preset == preset ? .accentColor : .secondary.opacity(0.3))
                }
            }

            HStack(spacing: 12) {
                Toggle("Secure", isOn: Binding(
                    get: { bridge.config.secure },
                    set: { bridge.setSecure($0) }
                ))
                Toggle("Multiline", isOn: Binding(
                    get: { bridge.config.multiline },
                    set: { bridge.setMultiline($0) }
                ))
                Toggle("Read Only", isOn: Binding(
                    get: { bridge.config.readOnly },
                    set: { bridge.setReadOnly($0) }
                ))
                Toggle("Styled Spans", isOn: Binding(
                    get: { bridge.config.enableSpans },
                    set: { bridge.setEnableSpans($0) }
                ))
                Spacer()
                Button("Reset (value_gen++)") {
                    bridge.resetValue()
                }
                Button("Clear") {
                    bridge.clearValue()
                }
            }
            .toggleStyle(.checkbox)

            NvSceneCanvasView(controller: bridge.controller)
                .frame(width: 520, height: bridge.config.effectiveMultiline ? 124 : 52)
                .clipShape(RoundedRectangle(cornerRadius: 8))

            Text(
                "Mode: \(bridge.config.effectiveModeLabel) | " +
                "Changes: \(bridge.changeCount) | " +
                "Submits: \(bridge.submitCount) | " +
                "value_gen: \(bridge.config.valueGen) | " +
                "Last submit: \"\(bridge.lastSubmitted)\""
            )
            .font(.footnote.monospaced())
            .foregroundStyle(.secondary)

            Spacer()
        }
        .padding(20)
        .frame(minWidth: 680, minHeight: 340)
    }
}
