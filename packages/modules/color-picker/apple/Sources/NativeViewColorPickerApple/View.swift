#if canImport(SwiftUI)
import CoreGraphics
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI color picker view for app hosts and previews.
public struct NvColorPickerDisplayView: View {
    public nonisolated let model: NvColorPickerModel
    public nonisolated let onChange: (@Sendable (Rgba) -> Void)?
    public nonisolated let onCommit: (@Sendable (Rgba) -> Void)?
    @State private var snapRev: UInt = 0

    public nonisolated init(
        model: NvColorPickerModel,
        onChange: (@Sendable (Rgba) -> Void)? = nil,
        onCommit: (@Sendable (Rgba) -> Void)? = nil
    ) {
        self.model = model
        self.onChange = onChange
        self.onCommit = onCommit
    }

    @MainActor
    internal func dispatchColorChange(_ candidate: CGColor) {
        guard !model.disabled,
              let rgba = NvColorPickerModel.srgbRgba(from: candidate, supportsAlpha: model.supportsAlpha)
        else { return }
        onChange?(rgba)
        onCommit?(rgba)
    }

    @MainActor
    internal func makeColorBinding() -> Binding<CGColor> {
        Binding<CGColor>(
            get: {
                _ = snapRev
                return model.srgbCGColor
            },
            set: { newCGColor in
                dispatchColorChange(newCGColor)
                snapRev &+= 1
            }
        )
    }

    public var body: some View {
        let _ = snapRev
        #if os(macOS) || os(iOS) || os(visionOS)
        ColorPicker(model.label, selection: makeColorBinding(), supportsOpacity: model.supportsAlpha)
            .labelsHidden()
            .disabled(model.disabled)
        #else
        let c = model.normalizedValue
        RoundedRectangle(cornerRadius: CGFloat(NvColorPickerPolicy.colorPickerCornerRadiusPx))
            .fill(Color(.sRGB, red: Double(c.r) / 255.0, green: Double(c.g) / 255.0, blue: Double(c.b) / 255.0, opacity: Double(c.a) / 255.0))
            .opacity(model.disabled ? NvColorPickerModel.disabledAlpha : 1.0)
        #endif
    }
}
#endif
