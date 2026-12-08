#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI
#if os(macOS)
import AppKit
#elseif os(iOS) || os(visionOS)
import UIKit
#endif

#if os(macOS)
/// Native AppKit `NSDatePicker` representable preserving 12h/24h locale (`en_US`/`en_GB`),
/// `.hourMinute` vs `.hourMinuteSecond` (`stepSeconds % 60 != 0`), UTC zero-DST reference date,
/// `[min, max]` clamping, tint, RTL, and async-safe controlled snapback.
public struct NvAppleTimePickerRepresentable: NSViewRepresentable {
    public let model: NvTimePickerModel
    public let isDisabled: Bool
    public let isRtl: Bool
    public let tintColorOverride: Color?
    public let onChange: @MainActor (Int32) -> Void

    public init(
        model: NvTimePickerModel,
        isDisabled: Bool,
        isRtl: Bool = false,
        tintColorOverride: Color? = nil,
        onChange: @escaping @MainActor (Int32) -> Void
    ) {
        self.model = model
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.tintColorOverride = tintColorOverride
        self.onChange = onChange
    }

    @MainActor
    public final class Coordinator: NSObject {
        var model = NvTimePickerModel()
        var isDisabled = false
        var syncing = false
        var onChange: (@MainActor (Int32) -> Void)?

        @objc func handleAction(_ sender: Any?) {
            guard !syncing, let picker = sender as? NSDatePicker else { return }
            if !isDisabled, let raw = NvTimePickerModel.seconds(from: picker.dateValue) {
                let clamped = model.clamp(raw)
                if clamped != NvTimePickerModel.timeNone && clamped != model.clampedValue {
                    onChange?(clamped)
                }
            }
            // Defer controlled snapback to the next MainActor turn so async SwiftUI state updates
            // accepted by the parent never visibly flicker before updateNSView runs.
            Task { @MainActor [weak self, weak picker] in
                guard let self, let picker, !self.syncing else { return }
                let expected = self.model.displaySeconds
                if NvTimePickerModel.seconds(from: picker.dateValue) != expected {
                    self.syncing = true
                    picker.dateValue = self.model.displayDate
                    self.syncing = false
                }
            }
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeNSView(context: Context) -> NSDatePicker {
        let picker = NSDatePicker(frame: .zero)
        picker.datePickerStyle = .textFieldAndStepper
        picker.datePickerElements = model.showsSeconds ? .hourMinuteSecond : .hourMinute
        picker.calendar = NvTimePickerModel.utcGregorianCalendar
        picker.timeZone = NvTimePickerModel.utcTimeZone
        picker.locale = NvTimePickerModel.locale(use24h: model.use24h)
        picker.target = context.coordinator
        picker.action = #selector(Coordinator.handleAction(_:))
        updateNSView(picker, context: context)
        return picker
    }

    public func updateNSView(_ picker: NSDatePicker, context: Context) {
        let coord = context.coordinator
        coord.model = model
        coord.isDisabled = isDisabled
        coord.onChange = onChange

        let elements: NSDatePicker.ElementFlags = model.showsSeconds ? .hourMinuteSecond : .hourMinute
        let targetLocale = NvTimePickerModel.locale(use24h: model.use24h)
        let (lo, hi) = model.normalizedBounds
        let targetSecs = model.displaySeconds
        let minNS = model.minDate
        let maxNS = model.maxDate
        let localeChanged = picker.locale?.identifier != targetLocale.identifier
        let minChanged = (picker.minDate == nil) != (minNS == nil)
            || (minNS != nil && picker.minDate.flatMap { NvTimePickerModel.seconds(from: $0) } != lo)
        let maxChanged = (picker.maxDate == nil) != (maxNS == nil)
            || (maxNS != nil && picker.maxDate.flatMap { NvTimePickerModel.seconds(from: $0) } != hi)
        let valChanged = NvTimePickerModel.seconds(from: picker.dateValue) != targetSecs
        if picker.datePickerElements != elements || localeChanged || minChanged || maxChanged || valChanged {
            coord.syncing = true
            if picker.datePickerElements != elements {
                picker.datePickerElements = elements
            }
            if localeChanged {
                picker.locale = targetLocale
            }
            if valChanged || minChanged || maxChanged {
                picker.minDate = nil
                picker.maxDate = nil
                if valChanged {
                    picker.dateValue = model.displayDate
                }
                picker.minDate = minNS
                picker.maxDate = maxNS
            }
            coord.syncing = false
        }

        picker.isEnabled = !isDisabled
        picker.userInterfaceLayoutDirection = isRtl ? .rightToLeft : .leftToRight
        if let override = tintColorOverride {
            picker.textColor = NSColor(override)
        } else if let t = model.tint {
            picker.textColor = NSColor(
                srgbRed: CGFloat(t.r) / 255.0,
                green: CGFloat(t.g) / 255.0,
                blue: CGFloat(t.b) / 255.0,
                alpha: CGFloat(t.a) / 255.0
            )
        } else {
            picker.textColor = .controlTextColor
        }
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSDatePicker, context: Context) -> CGSize? {
        let fit = nsView.fittingSize
        let naturalW = fit.width > 0 ? ceil(fit.width) : CGFloat(NvTimePickerModel.defaultWidthPx)
        let naturalH = fit.height > 0 ? ceil(fit.height) : CGFloat(NvTimePickerModel.defaultHeightPx)
        let w = proposal.width.map { min($0, naturalW) } ?? naturalW
        let h = proposal.height.map { min($0, naturalH) } ?? naturalH
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleNSView(_ nsView: NSDatePicker, coordinator: Coordinator) {
        nsView.target = nil
        nsView.action = nil
        coordinator.onChange = nil
    }
}
#elseif os(iOS) || os(visionOS)
/// Native UIKit `UIDatePicker` representable preserving `.time` compact mode, 12h/24h locale,
/// `minuteInterval`, UTC zero-DST reference date, `[min, max]` clamping, tint, and snapback.
public struct NvAppleTimePickerRepresentable: UIViewRepresentable {
    public let model: NvTimePickerModel
    public let isDisabled: Bool
    public let isRtl: Bool
    public let tintColorOverride: Color?
    public let onChange: @MainActor (Int32) -> Void

    public init(
        model: NvTimePickerModel,
        isDisabled: Bool,
        isRtl: Bool = false,
        tintColorOverride: Color? = nil,
        onChange: @escaping @MainActor (Int32) -> Void
    ) {
        self.model = model
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.tintColorOverride = tintColorOverride
        self.onChange = onChange
    }

    @MainActor
    public final class Coordinator: NSObject {
        var model = NvTimePickerModel()
        var isDisabled = false
        var syncing = false
        var onChange: (@MainActor (Int32) -> Void)?

        @objc func handleAction(_ sender: UIDatePicker) {
            guard !syncing else { return }
            if !isDisabled, let raw = NvTimePickerModel.seconds(from: sender.date) {
                let clamped = model.clamp(raw)
                if clamped != NvTimePickerModel.timeNone && clamped != model.clampedValue {
                    onChange?(clamped)
                }
            }
            // Defer controlled snapback to the next MainActor turn so accepted async SwiftUI
            // state updates never flicker or disrupt an open compact popover.
            Task { @MainActor [weak self, weak sender] in
                guard let self, let sender, !self.syncing else { return }
                let expected = self.model.displaySeconds
                if NvTimePickerModel.seconds(from: sender.date) != expected {
                    self.syncing = true
                    sender.setDate(self.model.displayDate, animated: false)
                    self.syncing = false
                }
            }
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeUIView(context: Context) -> UIDatePicker {
        let picker = UIDatePicker(frame: .zero)
        picker.datePickerMode = .time
        picker.preferredDatePickerStyle = .compact
        picker.contentHorizontalAlignment = .leading
        picker.calendar = NvTimePickerModel.utcGregorianCalendar
        picker.timeZone = NvTimePickerModel.utcTimeZone
        picker.locale = NvTimePickerModel.locale(use24h: model.use24h)
        picker.addTarget(context.coordinator, action: #selector(Coordinator.handleAction(_:)), for: .valueChanged)
        updateUIView(picker, context: context)
        return picker
    }

    public func updateUIView(_ picker: UIDatePicker, context: Context) {
        let coord = context.coordinator
        coord.model = model
        coord.isDisabled = isDisabled
        coord.onChange = onChange

        let interval = model.iosMinuteInterval
        let targetLocale = NvTimePickerModel.locale(use24h: model.use24h)
        let (lo, hi) = model.normalizedBounds
        let targetSecs = model.displaySeconds
        let minNS = model.minDate
        let maxNS = model.maxDate
        let localeChanged = picker.locale?.identifier != targetLocale.identifier
        let minChanged = (picker.minimumDate == nil) != (minNS == nil)
            || (minNS != nil && picker.minimumDate.flatMap { NvTimePickerModel.seconds(from: $0) } != lo)
        let maxChanged = (picker.maximumDate == nil) != (maxNS == nil)
            || (maxNS != nil && picker.maximumDate.flatMap { NvTimePickerModel.seconds(from: $0) } != hi)
        let valChanged = NvTimePickerModel.seconds(from: picker.date) != targetSecs
        if localeChanged || picker.minuteInterval != interval || minChanged || maxChanged || valChanged {
            coord.syncing = true
            if localeChanged {
                picker.locale = targetLocale
            }
            if picker.minuteInterval != interval {
                picker.minuteInterval = interval
            }
            if valChanged || minChanged || maxChanged {
                picker.minimumDate = nil
                picker.maximumDate = nil
                if valChanged {
                    picker.setDate(model.displayDate, animated: false)
                }
                picker.minimumDate = minNS
                picker.maximumDate = maxNS
            }
            coord.syncing = false
        }

        picker.isEnabled = !isDisabled
        picker.semanticContentAttribute = isRtl ? .forceRightToLeft : .forceLeftToRight
        if let override = tintColorOverride {
            picker.tintColor = UIColor(override)
        } else if let t = model.tint {
            picker.tintColor = UIColor(
                red: CGFloat(t.r) / 255.0,
                green: CGFloat(t.g) / 255.0,
                blue: CGFloat(t.b) / 255.0,
                alpha: CGFloat(t.a) / 255.0
            )
        } else {
            picker.tintColor = nil
        }
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIDatePicker, context: Context) -> CGSize? {
        let compressed = uiView.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize)
        let fit = (compressed.width.isFinite && compressed.width > 0 && compressed.height.isFinite && compressed.height > 0)
            ? compressed
            : uiView.sizeThatFits(.zero)
        let naturalW = (fit.width.isFinite && fit.width > 0) ? ceil(fit.width) : CGFloat(NvTimePickerModel.defaultWidthPx)
        let naturalH = (fit.height.isFinite && fit.height > 0) ? ceil(fit.height) : CGFloat(NvTimePickerModel.defaultHeightPx)
        let w = proposal.width.map { min($0, naturalW) } ?? naturalW
        let h = proposal.height.map { min($0, naturalH) } ?? naturalH
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleUIView(_ uiView: UIDatePicker, coordinator: Coordinator) {
        uiView.removeTarget(coordinator, action: nil, for: .allEvents)
        coordinator.onChange = nil
    }
}
#endif

/// Concrete standalone SwiftUI time picker view for app hosts and previews.
public struct NvTimePickerDisplayView: View {
    public nonisolated let model: NvTimePickerModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int32) -> Void)?
    @Environment(\.layoutDirection) private var layoutDirection

    public nonisolated init(
        model: NvTimePickerModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Int32) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
    }

    @MainActor
    internal func dispatchTimeChange(_ candidateSeconds: Int32) {
        guard !model.disabled else { return }
        let clamped = model.clamp(candidateSeconds)
        if clamped != NvTimePickerModel.timeNone && clamped != model.clampedValue {
            onChange?(clamped)
        }
    }

    public var body: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        NvAppleTimePickerRepresentable(
            model: model,
            isDisabled: model.disabled,
            isRtl: layoutDirection == .rightToLeft,
            tintColorOverride: tintOverride,
            onChange: { dispatchTimeChange($0) }
        )
        #else
        Text(model.displayText)
        #endif
    }
}
#endif
