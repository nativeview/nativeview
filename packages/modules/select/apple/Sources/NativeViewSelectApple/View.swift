#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI select view for app hosts and previews.
public struct NvSelectDisplayView: View {
    public nonisolated let model: NvSelectModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int) -> Void)?
    @State private var snapRev: UInt = 0

    public nonisolated init(
        model: NvSelectModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Int) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
    }

    @MainActor
    internal func makeSelectionBinding() -> Binding<Int> {
        Binding<Int>(
            get: {
                _ = snapRev
                return model.validSelectedIndex ?? -1
            },
            set: { newIdx in
                if !model.disabled, newIdx >= 0, newIdx < model.options.count, !model.options[newIdx].disabled {
                    onChange?(newIdx)
                }
                snapRev &+= 1
            }
        )
    }

    public var body: some View {
        let _ = snapRev
        let tint: Color? = tintOverride ?? model.tint.map {
            Color(.sRGB, red: Double($0.r) / 255.0, green: Double($0.g) / 255.0, blue: Double($0.b) / 255.0, opacity: Double($0.a) / 255.0)
        }
        let picker = Picker(selection: makeSelectionBinding()) {
            if model.validSelectedIndex == nil {
                Text(model.placeholder).tag(-1)
            }
            ForEach(Array(model.options.enumerated()), id: \.offset) { idx, opt in
                Text(opt.label)
                    .tag(idx)
                    .disabled(opt.disabled)
            }
        } label: {
            EmptyView()
        }
        .labelsHidden()
        .disabled(model.disabled)
        .tint(tint)

        #if os(macOS) || os(iOS) || os(visionOS)
        picker.pickerStyle(.menu)
        #else
        picker
        #endif
    }
}
#endif
