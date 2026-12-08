#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI segmented control view for app hosts and previews.
public struct NvSegmentedControlDisplayView: View {
    public nonisolated let model: NvSegmentedControlModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int) -> Void)?
    @State private var snapRev: UInt = 0

    public nonisolated init(
        model: NvSegmentedControlModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Int) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
    }

    @MainActor
    internal func selectSegment(_ index: Int) {
        guard !model.disabled,
              index >= 0,
              index < model.options.count,
              !model.options[index].disabled
        else { return }
        onChange?(index)
    }

    @MainActor
    internal func makeSelectionBinding() -> Binding<Int> {
        Binding<Int>(
            get: {
                _ = snapRev
                return model.validSelectedIndex ?? -1
            },
            set: { newIdx in
                selectSegment(newIdx)
                snapRev &+= 1
            }
        )
    }

    public var body: some View {
        let _ = snapRev
        let tint: Color? = tintOverride ?? model.tint.map {
            Color(.sRGB, red: Double($0.r) / 255.0, green: Double($0.g) / 255.0, blue: Double($0.b) / 255.0, opacity: Double($0.a) / 255.0)
        }
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        Picker(model.label, selection: makeSelectionBinding()) {
            ForEach(Array(model.options.enumerated()), id: \.offset) { idx, opt in
                Text(opt.label)
                    .tag(idx)
                    .disabled(opt.disabled)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .disabled(model.disabled)
        .tint(tint)
        #else
        Text(model.displayText)
        #endif
    }
}
#endif
