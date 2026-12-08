#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI
#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif

#if os(macOS)
/// Native AppKit `NSSegmentedControl` representable preserving per-segment `setEnabled(_:forSegment:)`,
/// RTL `userInterfaceLayoutDirection`, `segmentDistribution = .fillEqually`, and controlled snapback.
public struct NvAppleSegmentedRepresentable: NSViewRepresentable {
    public let options: [NvSegmentOption]
    public let selectedIndex: Int?
    public let isDisabled: Bool
    public let isRtl: Bool
    public let tint: Rgba?
    public let tintColorOverride: Color?
    public let onSelect: @MainActor (Int) -> Void

    public init(
        options: [NvSegmentOption],
        selectedIndex: Int?,
        isDisabled: Bool,
        isRtl: Bool,
        tint: Rgba? = nil,
        tintColorOverride: Color? = nil,
        onSelect: @escaping @MainActor (Int) -> Void
    ) {
        self.options = options
        self.selectedIndex = selectedIndex
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.tint = tint
        self.tintColorOverride = tintColorOverride
        self.onSelect = onSelect
    }

    @MainActor
    public final class Coordinator: NSObject {
        var options: [NvSegmentOption] = []
        var controlledIndex: Int = -1
        var isDisabled: Bool = false
        var syncing: Bool = false
        var onSelect: (@MainActor (Int) -> Void)?

        func syncSelection(on control: NSSegmentedControl) {
            syncing = true
            let idx = controlledIndex
            if idx >= 0 && idx < options.count && idx < control.segmentCount {
                if control.selectedSegment != idx {
                    control.selectedSegment = idx
                }
            } else {
                for i in 0..<control.segmentCount where control.isSelected(forSegment: i) {
                    control.setSelected(false, forSegment: i)
                }
                if control.selectedSegment != -1 {
                    control.selectedSegment = -1
                }
            }
            syncing = false
        }

        @objc func handleAction(_ sender: Any?) {
            guard !syncing, let control = sender as? NSSegmentedControl else { return }
            let chosen = control.selectedSegment
            if !isDisabled,
               chosen >= 0,
               chosen < options.count,
               chosen != controlledIndex,
               !options[chosen].disabled
            {
                onSelect?(chosen)
            }
            syncSelection(on: control)
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeNSView(context: Context) -> NSSegmentedControl {
        let control = NSSegmentedControl(frame: .zero)
        control.trackingMode = .selectOne
        control.segmentDistribution = .fillEqually
        control.target = context.coordinator
        control.action = #selector(Coordinator.handleAction(_:))
        updateNSView(control, context: context)
        return control
    }

    public func updateNSView(_ control: NSSegmentedControl, context: Context) {
        let coord = context.coordinator
        let optionsChanged = coord.options != options || control.segmentCount != options.count
        coord.options = options
        coord.controlledIndex = selectedIndex ?? -1
        coord.isDisabled = isDisabled
        coord.onSelect = onSelect

        if optionsChanged {
            coord.syncing = true
            control.segmentCount = options.count
            for (idx, opt) in options.enumerated() {
                control.setLabel(opt.label, forSegment: idx)
                control.setEnabled(!opt.disabled, forSegment: idx)
            }
            coord.syncing = false
        }
        coord.syncSelection(on: control)
        control.isEnabled = !isDisabled
        control.userInterfaceLayoutDirection = isRtl ? .rightToLeft : .leftToRight
        if let override = tintColorOverride {
            control.selectedSegmentBezelColor = NSColor(override)
        } else if let t = tint {
            control.selectedSegmentBezelColor = NSColor(
                srgbRed: CGFloat(t.r) / 255.0,
                green: CGFloat(t.g) / 255.0,
                blue: CGFloat(t.b) / 255.0,
                alpha: CGFloat(t.a) / 255.0
            )
        } else {
            control.selectedSegmentBezelColor = nil
        }
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSSegmentedControl, context: Context) -> CGSize? {
        let fit = nsView.fittingSize
        let w = proposal.width ?? (fit.width > 0 ? fit.width : CGFloat(NvSegmentedControlModel.minSegmentWidthPx) * 2)
        let h = proposal.height ?? (fit.height > 0 ? fit.height : CGFloat(NvSegmentedControlModel.defaultHeightPx))
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleNSView(_ nsView: NSSegmentedControl, coordinator: Coordinator) {
        nsView.target = nil
        nsView.action = nil
        coordinator.onSelect = nil
    }
}
#elseif os(iOS) || os(tvOS) || os(visionOS)
/// Native UIKit `UISegmentedControl` representable preserving per-segment `setEnabled(_:forSegmentAt:)`,
/// RTL `semanticContentAttribute`, in-place updates, and controlled snapback.
public struct NvAppleSegmentedRepresentable: UIViewRepresentable {
    public let options: [NvSegmentOption]
    public let selectedIndex: Int?
    public let isDisabled: Bool
    public let isRtl: Bool
    public let tint: Rgba?
    public let tintColorOverride: Color?
    public let onSelect: @MainActor (Int) -> Void

    public init(
        options: [NvSegmentOption],
        selectedIndex: Int?,
        isDisabled: Bool,
        isRtl: Bool,
        tint: Rgba? = nil,
        tintColorOverride: Color? = nil,
        onSelect: @escaping @MainActor (Int) -> Void
    ) {
        self.options = options
        self.selectedIndex = selectedIndex
        self.isDisabled = isDisabled
        self.isRtl = isRtl
        self.tint = tint
        self.tintColorOverride = tintColorOverride
        self.onSelect = onSelect
    }

    @MainActor
    public final class Coordinator: NSObject {
        var options: [NvSegmentOption] = []
        var controlledIndex: Int = -1
        var isDisabled: Bool = false
        var syncing: Bool = false
        var onSelect: (@MainActor (Int) -> Void)?

        func syncSelection(on control: UISegmentedControl) {
            syncing = true
            let targetIdx = (controlledIndex >= 0 && controlledIndex < options.count && controlledIndex < control.numberOfSegments)
                ? controlledIndex
                : UISegmentedControl.noSegment
            if control.selectedSegmentIndex != targetIdx {
                control.selectedSegmentIndex = targetIdx
            }
            syncing = false
        }

        @objc func handleAction(_ sender: UISegmentedControl) {
            guard !syncing else { return }
            let chosen = sender.selectedSegmentIndex
            if !isDisabled,
               chosen >= 0,
               chosen < options.count,
               chosen != controlledIndex,
               !options[chosen].disabled
            {
                onSelect?(chosen)
            }
            syncSelection(on: sender)
        }
    }

    public func makeCoordinator() -> Coordinator { Coordinator() }

    public func makeUIView(context: Context) -> UISegmentedControl {
        let control = UISegmentedControl(frame: .zero)
        control.addTarget(context.coordinator, action: #selector(Coordinator.handleAction(_:)), for: .valueChanged)
        updateUIView(control, context: context)
        return control
    }

    public func updateUIView(_ control: UISegmentedControl, context: Context) {
        let coord = context.coordinator
        let optionsChanged = coord.options != options || control.numberOfSegments != options.count
        coord.options = options
        coord.controlledIndex = selectedIndex ?? -1
        coord.isDisabled = isDisabled
        coord.onSelect = onSelect

        if optionsChanged {
            coord.syncing = true
            if control.numberOfSegments == options.count {
                for (idx, opt) in options.enumerated() {
                    control.setTitle(opt.label, forSegmentAt: idx)
                    control.setEnabled(!opt.disabled, forSegmentAt: idx)
                }
            } else {
                control.removeAllSegments()
                for (idx, opt) in options.enumerated() {
                    control.insertSegment(withTitle: opt.label, at: idx, animated: false)
                    control.setEnabled(!opt.disabled, forSegmentAt: idx)
                }
            }
            coord.syncing = false
        }
        coord.syncSelection(on: control)
        control.isEnabled = !isDisabled
        control.semanticContentAttribute = isRtl ? .forceRightToLeft : .forceLeftToRight
        if let override = tintColorOverride {
            control.selectedSegmentTintColor = UIColor(override)
        } else if let t = tint {
            control.selectedSegmentTintColor = UIColor(
                red: CGFloat(t.r) / 255.0,
                green: CGFloat(t.g) / 255.0,
                blue: CGFloat(t.b) / 255.0,
                alpha: CGFloat(t.a) / 255.0
            )
        } else {
            control.selectedSegmentTintColor = nil
        }
    }

    public func sizeThatFits(_ proposal: ProposedViewSize, uiView: UISegmentedControl, context: Context) -> CGSize? {
        let fit = uiView.sizeThatFits(.zero)
        let w = proposal.width ?? (fit.width > 0 ? fit.width : CGFloat(NvSegmentedControlModel.minSegmentWidthPx) * 2)
        let h = proposal.height ?? (fit.height > 0 ? fit.height : CGFloat(NvSegmentedControlModel.defaultHeightPx))
        return CGSize(width: max(0, w), height: max(0, h))
    }

    public static func dismantleUIView(_ uiView: UISegmentedControl, coordinator: Coordinator) {
        uiView.removeTarget(coordinator, action: nil, for: .allEvents)
        coordinator.onSelect = nil
    }
}
#endif

/// Concrete standalone SwiftUI segmented control view for app hosts and previews.
public struct NvSegmentedControlDisplayView: View {
    public nonisolated let model: NvSegmentedControlModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Int) -> Void)?
    @Environment(\.layoutDirection) private var layoutDirection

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
              index != model.validSelectedIndex,
              !model.options[index].disabled
        else { return }
        onChange?(index)
    }

    public var body: some View {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        NvAppleSegmentedRepresentable(
            options: model.options,
            selectedIndex: model.validSelectedIndex,
            isDisabled: model.disabled,
            isRtl: layoutDirection == .rightToLeft,
            tint: model.tint,
            tintColorOverride: tintOverride,
            onSelect: { selectSegment($0) }
        )
        #else
        Text(model.displayText)
        #endif
    }
}
#endif
