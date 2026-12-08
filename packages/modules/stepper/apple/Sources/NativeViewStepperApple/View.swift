#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI
#if os(macOS)
import AppKit
#elseif os(iOS) || os(visionOS)
import UIKit
#endif

#if os(macOS)
/// Native AppKit `NSStepper` representable preserving `minValue`, `maxValue`, `increment`,
/// `valueWraps`, programmatic update suppression, controlled snapback, and `Change` + `Commit`.
public struct NvAppleStepperRepresentable: NSViewRepresentable {
    public let model: NvStepperModel
    public let isDisabled: Bool
    public let isRtl: Bool
    public let onStep: @MainActor (Float) -> Void

    public init(
        model: NvStepperModel,
        isDisabled: Bool,
        isRtl: Bool = false,
        onStep: @escaping @MainActor (Float) -> Void
    ) {
        self.model = model
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.onStep = onStep
    }

    @MainActor
    public final class Coordinator: NSObject {
        var minVal: Float = 0
        var maxVal: Float = 100
        var controlledValue: Float = 0
        var interactive = true
        var syncing = false
        var onStep: (@MainActor (Float) -> Void)?

        @objc func handleAction(_ sender: Any?) {
            guard !syncing, interactive, let stepper = sender as? NSStepper else { return }
            let next = NvStepperModel.clampValue(Float(stepper.doubleValue), min: minVal, max: maxVal)
            if next != controlledValue {
                onStep?(next)
            }
            if abs(stepper.doubleValue - Double(controlledValue)) > 1e-6 {
                syncing = true
                stepper.doubleValue = Double(controlledValue)
                syncing = false
            }
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeNSView(context: Context) -> NSStepper {
        let stepper = NSStepper(frame: .zero)
        stepper.autorepeat = true
        stepper.target = context.coordinator
        stepper.action = #selector(Coordinator.handleAction(_:))
        updateNSView(stepper, context: context)
        return stepper
    }

    public func updateNSView(_ stepper: NSStepper, context: Context) {
        let (lo, hi) = model.normalizedBounds
        let st = model.normalizedStep
        let clamped = model.clampedValue
        let interactive = !isDisabled && hi > lo

        let coord = context.coordinator
        coord.minVal = lo
        coord.maxVal = hi
        coord.controlledValue = clamped
        coord.interactive = interactive
        coord.onStep = onStep

        coord.syncing = true
        stepper.minValue = Double(lo)
        stepper.maxValue = Double(hi > lo ? hi : lo)
        stepper.increment = Double(st)
        stepper.valueWraps = model.wraps
        stepper.doubleValue = Double(clamped)
        coord.syncing = false

        stepper.isEnabled = interactive
        stepper.userInterfaceLayoutDirection = isRtl ? .rightToLeft : .leftToRight
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSStepper, context: Context) -> CGSize? {
        let fit = nsView.fittingSize
        let naturalW = fit.width > 0 ? ceil(fit.width) : CGFloat(NvStepperModel.defaultWidthPx)
        let naturalH = fit.height > 0 ? ceil(fit.height) : CGFloat(NvStepperModel.defaultHeightPx)
        let w = proposal.width.map { min($0, naturalW) } ?? naturalW
        let h = proposal.height.map { min($0, naturalH) } ?? naturalH
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleNSView(_ nsView: NSStepper, coordinator: Coordinator) {
        nsView.target = nil
        nsView.action = nil
        coordinator.onStep = nil
    }
}
#elseif os(iOS) || os(visionOS)
/// Native UIKit `UIStepper` representable preserving `minimumValue`, `maximumValue`, `stepValue`,
/// `wraps`, `tintColor`, programmatic update suppression, controlled snapback, and `Change` + `Commit`.
public struct NvAppleStepperRepresentable: UIViewRepresentable {
    public let model: NvStepperModel
    public let isDisabled: Bool
    public let isRtl: Bool
    public let tintColorOverride: Color?
    public let onStep: @MainActor (Float) -> Void

    public init(
        model: NvStepperModel,
        isDisabled: Bool,
        isRtl: Bool = false,
        tintColorOverride: Color? = nil,
        onStep: @escaping @MainActor (Float) -> Void
    ) {
        self.model = model
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.tintColorOverride = tintColorOverride
        self.onStep = onStep
    }

    @MainActor
    public final class Coordinator: NSObject {
        var minVal: Float = 0
        var maxVal: Float = 100
        var controlledValue: Float = 0
        var interactive = true
        var syncing = false
        var onStep: (@MainActor (Float) -> Void)?

        @objc func handleAction(_ sender: UIStepper) {
            guard !syncing, interactive else { return }
            let next = NvStepperModel.clampValue(Float(sender.value), min: minVal, max: maxVal)
            if next != controlledValue {
                onStep?(next)
            }
            if abs(sender.value - Double(controlledValue)) > 1e-6 {
                syncing = true
                sender.value = Double(controlledValue)
                syncing = false
            }
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeUIView(context: Context) -> UIStepper {
        let stepper = UIStepper(frame: .zero)
        stepper.isContinuous = true
        stepper.autorepeat = true
        stepper.addTarget(context.coordinator, action: #selector(Coordinator.handleAction(_:)), for: .valueChanged)
        updateUIView(stepper, context: context)
        return stepper
    }

    public func updateUIView(_ stepper: UIStepper, context: Context) {
        let (lo, hi) = model.normalizedBounds
        let st = model.normalizedStep
        let clamped = model.clampedValue
        let interactive = !isDisabled && hi > lo

        let coord = context.coordinator
        coord.minVal = lo
        coord.maxVal = hi
        coord.controlledValue = clamped
        coord.interactive = interactive
        coord.onStep = onStep

        let safeMin = Double(lo)
        let safeMax = hi > lo ? Double(hi) : safeMin + 1.0
        coord.syncing = true
        if safeMin >= stepper.maximumValue {
            stepper.maximumValue = safeMax
            stepper.minimumValue = safeMin
        } else {
            stepper.minimumValue = safeMin
            stepper.maximumValue = safeMax
        }
        stepper.stepValue = Double(st)
        stepper.wraps = model.wraps
        stepper.value = Double(clamped)
        coord.syncing = false

        stepper.isEnabled = interactive
        stepper.semanticContentAttribute = isRtl ? .forceRightToLeft : .forceLeftToRight
        if let override = tintColorOverride {
            stepper.tintColor = UIColor(override)
        } else if let t = model.tint {
            stepper.tintColor = UIColor(
                red: CGFloat(t.r) / 255.0,
                green: CGFloat(t.g) / 255.0,
                blue: CGFloat(t.b) / 255.0,
                alpha: CGFloat(t.a) / 255.0
            )
        } else {
            stepper.tintColor = nil
        }
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: UIStepper, context: Context) -> CGSize? {
        let fit = uiView.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude))
        let w = proposal.width ?? (fit.width > 0 ? ceil(fit.width) : CGFloat(NvStepperModel.defaultWidthPx))
        let h = proposal.height ?? (fit.height > 0 ? ceil(fit.height) : CGFloat(NvStepperModel.defaultHeightPx))
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleUIView(_ uiView: UIStepper, coordinator: Coordinator) {
        uiView.removeTarget(coordinator, action: nil, for: .allEvents)
        coordinator.onStep = nil
    }
}
#endif

/// Concrete standalone SwiftUI stepper view for app hosts and previews.
public struct NvStepperDisplayView: View {
    public nonisolated let model: NvStepperModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Float) -> Void)?
    public nonisolated let onCommit: (@Sendable (Float) -> Void)?
    @Environment(\.layoutDirection) private var layoutDirection

    public nonisolated init(
        model: NvStepperModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Float) -> Void)? = nil,
        onCommit: (@Sendable (Float) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
        self.onCommit = onCommit
    }

    @MainActor
    internal func dispatchStep(_ next: Float) {
        let (lo, hi) = model.normalizedBounds
        guard !model.disabled, hi > lo else { return }
        let clamped = NvStepperModel.clampValue(next, min: lo, max: hi)
        guard clamped != model.clampedValue else { return }
        onChange?(clamped)
        onCommit?(clamped)
    }

    public var body: some View {
        #if os(macOS)
        NvAppleStepperRepresentable(
            model: model,
            isDisabled: model.disabled,
            isRtl: layoutDirection == .rightToLeft,
            onStep: { dispatchStep($0) }
        )
        .opacity(model.disabled ? NvStepperModel.disabledAlpha : 1.0)
        #elseif os(iOS) || os(visionOS)
        NvAppleStepperRepresentable(
            model: model,
            isDisabled: model.disabled,
            isRtl: layoutDirection == .rightToLeft,
            tintColorOverride: tintOverride,
            onStep: { dispatchStep($0) }
        )
        #else
        Text(model.formattedValue)
        #endif
    }
}
#endif
