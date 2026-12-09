#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI select view for app hosts and previews.
public struct NvSelectDisplayView: View {
    public nonisolated let model: NvSelectModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int) -> Void)?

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
    internal func selectOption(_ index: Int) {
        guard !model.disabled, index >= 0, index < model.options.count, !model.options[index].disabled else { return }
        onChange?(index)
    }

    public var body: some View {
        let tintRgba = model.tint ?? NvSelectModel.defaultTintColor
        let tint: Color = tintOverride ?? Color(
            .sRGB,
            red: Double(tintRgba.r) / 255.0,
            green: Double(tintRgba.g) / 255.0,
            blue: Double(tintRgba.b) / 255.0,
            opacity: Double(tintRgba.a) / 255.0
        )
        let popupRadius = CGFloat(NvSelectModel.clampedPopupCornerRadius(NvSelectModel.cornerRadiusPx))
        #if os(macOS) || os(iOS) || os(visionOS)
        Menu {
            ForEach(Array(model.options.enumerated()), id: \.offset) { idx, opt in
                Button {
                    selectOption(idx)
                } label: {
                    if model.validSelectedIndex == idx {
                        Label(opt.label, systemImage: "checkmark")
                    } else {
                        Text(opt.label)
                    }
                }
                .disabled(opt.disabled)
            }
        } label: {
            HStack(spacing: 6) {
                Text(model.displayText)
                    .lineLimit(1)
                    .foregroundStyle(model.isShowingPlaceholder ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.caption2)
            }
        }
        .contentShape(RoundedRectangle(cornerRadius: popupRadius))
        .disabled(model.disabled)
        .tint(tint)
        #else
        Text(model.displayText)
            .foregroundStyle(model.isShowingPlaceholder ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
        #endif
    }
}
#endif
