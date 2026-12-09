#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI date picker view for app hosts and previews.
public struct NvDatePickerDisplayView: View {
    public nonisolated let model: NvDatePickerModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int32) -> Void)?
    @State private var snapRev: UInt = 0

    public nonisolated init(
        model: NvDatePickerModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Int32) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
    }

    @MainActor
    internal func dispatchDateChange(_ newDate: Date) {
        if !model.disabled, let packed = NvDatePickerModel.packed(from: newDate) {
            let clamped = model.clamp(packed)
            if clamped != NvDatePickerModel.dateNone {
                onChange?(clamped)
            }
        }
    }

    @MainActor
    internal func makeDateBinding() -> Binding<Date> {
        Binding<Date>(
            get: {
                _ = snapRev
                return model.displayDate()
            },
            set: { newDate in
                dispatchDateChange(newDate)
                snapRev &+= 1
            }
        )
    }

    @ViewBuilder
    private var nativePicker: some View {
        #if !os(tvOS) && !os(watchOS)
        let binding = makeDateBinding()
        Group {
            switch (model.minDate, model.maxDate) {
            case let (lo?, hi?):
                let range = lo <= hi ? lo...hi : hi...lo
                DatePicker("", selection: binding, in: range, displayedComponents: .date)
            case let (lo?, nil):
                DatePicker("", selection: binding, in: lo..., displayedComponents: .date)
            case let (nil, hi?):
                DatePicker("", selection: binding, in: ...hi, displayedComponents: .date)
            case (nil, nil):
                DatePicker("", selection: binding, displayedComponents: .date)
            }
        }
        .datePickerStyle(.compact)
        .labelsHidden()
        #else
        Text(model.displayText)
        #endif
    }

    public var body: some View {
        let _ = snapRev
        let tintRgba = model.tint ?? NvDatePickerModel.defaultTintColor
        let tint: Color = tintOverride ?? Color(
            .sRGB,
            red: Double(tintRgba.r) / 255.0,
            green: Double(tintRgba.g) / 255.0,
            blue: Double(tintRgba.b) / 255.0,
            opacity: Double(tintRgba.a) / 255.0
        )
        nativePicker
            .environment(\.calendar, NvDatePickerModel.utcGregorianCalendar)
            .environment(\.timeZone, NvDatePickerModel.utcTimeZone)
            .disabled(model.disabled)
            .tint(tint)
    }
}
#endif
