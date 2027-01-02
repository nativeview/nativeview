#if canImport(SwiftUI) && canImport(UIKit) && (os(iOS) || os(visionOS))
import NativeViewHost
import SwiftUI
import UIKit

/// Native `UISlider` wrapper for SwiftUI on iOS/visionOS exposing iOS 26+ `UISlider.Style.thumbless`,
/// `UISlider.TrackConfiguration` (ticks, `allowsTickValuesOnly`, `neutralValue`), and fluid edge
/// overscroll stretch events.
public struct NvUiKitSliderRepresentable: UIViewRepresentable {
    public let model: NvSliderModel
    public let disabled: Bool
    public let tint: UIColor?
    public let onChange: @MainActor (Float) -> Void
    public let onCommit: @MainActor (Float) -> Void
    public let onStretch: (@MainActor (Float) -> Void)?

    public init(
        model: NvSliderModel,
        disabled: Bool,
        tint: UIColor? = nil,
        onChange: @escaping @MainActor (Float) -> Void,
        onCommit: @escaping @MainActor (Float) -> Void,
        onStretch: (@MainActor (Float) -> Void)? = nil
    ) {
        self.model = model
        self.disabled = disabled
        self.tint = tint
        self.onChange = onChange
        self.onCommit = onCommit
        self.onStretch = onStretch
    }

    public func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    public func makeUIView(context: Context) -> UISlider {
        let slider = UISlider(frame: .zero)
        slider.isContinuous = true
        let c = context.coordinator
        slider.addTarget(c, action: #selector(Coordinator.handleTouchDown(_:)), for: .touchDown)
        slider.addTarget(c, action: #selector(Coordinator.handleChange(_:)), for: .valueChanged)
        slider.addTarget(c, action: #selector(Coordinator.handleCommit(_:)), for: [.touchUpInside, .touchUpOutside])
        slider.addTarget(c, action: #selector(Coordinator.handleCancel(_:)), for: .touchCancel)

        let stretchGesture = UILongPressGestureRecognizer(target: c, action: #selector(Coordinator.handleStretch(_:)))
        stretchGesture.minimumPressDuration = 0
        stretchGesture.allowableMovement = .greatestFiniteMagnitude
        stretchGesture.cancelsTouchesInView = false
        stretchGesture.delaysTouchesBegan = false
        stretchGesture.delaysTouchesEnded = false
        stretchGesture.delegate = c
        slider.addGestureRecognizer(stretchGesture)
        c.stretchGesture = stretchGesture

        applyProps(to: slider, coordinator: c)
        return slider
    }

    public func updateUIView(_ uiView: UISlider, context: Context) {
        context.coordinator.parent = self
        applyProps(to: uiView, coordinator: context.coordinator)
    }

    private func applyProps(to slider: UISlider, coordinator c: Coordinator) {
        let (lo, hi) = model.normalizedBounds
        let maxV = hi > lo ? hi : lo + 1
        let interactive = !disabled && hi > lo
        let q = model.quantizedValue

        c.syncing = true
        if !interactive {
            c.dragging = false
            c.emitStretch(0)
        }
        if abs(slider.minimumValue - lo) > 1e-6 { slider.minimumValue = lo }
        if abs(slider.maximumValue - maxV) > 1e-6 { slider.maximumValue = maxV }
        if !c.dragging && !slider.isTracking && abs(slider.value - q) > 1e-6 {
            slider.value = q
        }
        c.syncing = false

        slider.isEnabled = interactive
        slider.minimumTrackTintColor = tint
        c.stretchGesture?.isEnabled = model.isFluid && interactive

        #if compiler(>=6.2)
        if #available(iOS 26.0, visionOS 26.0, *) {
            let desiredStyle: UISlider.Style = model.isFluid ? .thumbless : .default
            if slider.sliderStyle != desiredStyle {
                slider.sliderStyle = desiredStyle
            }
            let maxTicks = UInt16(NvSliderPolicy.sliderMaxRenderedTicks)
            let visualTicks: UInt16 = model.tickCount >= 2 ? min(model.tickCount, maxTicks) : 0
            let allowsTickOnly = visualTicks >= 2 && model.snapToTicks && model.tickCount <= maxTicks
            let neutralFrac = model.neutralFraction
            let key = Coordinator.TrackConfigKey(
                tickCount: visualTicks,
                snapToTicks: allowsTickOnly,
                neutralFraction: neutralFrac
            )
            if c.lastTrackConfig != key {
                c.lastTrackConfig = key
                if visualTicks >= 2 {
                    slider.trackConfiguration = UISlider.TrackConfiguration(
                        allowsTickValuesOnly: allowsTickOnly,
                        neutralValue: neutralFrac ?? 0,
                        numberOfTicks: Int(visualTicks)
                    )
                } else if let nf = neutralFrac {
                    slider.trackConfiguration = UISlider.TrackConfiguration(
                        allowsTickValuesOnly: false,
                        neutralValue: nf,
                        ticks: []
                    )
                } else if slider.trackConfiguration != nil {
                    slider.trackConfiguration = nil
                }
            }
        } else {
            slider.setThumbImage(model.isFluid ? Self.clearThumbImage : nil, for: .normal)
        }
        #else
        slider.setThumbImage(model.isFluid ? Self.clearThumbImage : nil, for: .normal)
        #endif
    }

    private static let clearThumbImage: UIImage = {
        UIGraphicsImageRenderer(size: CGSize(width: 1, height: 1)).image { _ in }
    }()

    @MainActor
    public final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        struct TrackConfigKey: Equatable {
            let tickCount: UInt16
            let snapToTicks: Bool
            let neutralFraction: Float?
        }

        var parent: NvUiKitSliderRepresentable
        var syncing = false
        var dragging = false
        var lastStretch: Float = 0
        var lastTrackConfig: TrackConfigKey?
        weak var stretchGesture: UILongPressGestureRecognizer?

        init(parent: NvUiKitSliderRepresentable) {
            self.parent = parent
        }

        public func gestureRecognizer(
            _ gestureRecognizer: UIGestureRecognizer,
            shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer
        ) -> Bool {
            true
        }

        func emitStretch(_ stretchPx: Float) {
            let canonical: Float = (!stretchPx.isFinite || stretchPx == 0) ? 0 : stretchPx
            if abs(canonical - lastStretch) <= 1e-4 && !(canonical == 0 && lastStretch != 0) {
                return
            }
            lastStretch = canonical
            parent.onStretch?(canonical)
        }

        @objc func handleTouchDown(_ sender: UISlider) {
            dragging = true
        }

        @objc func handleChange(_ sender: UISlider) {
            guard !syncing, sender.isEnabled else { return }
            let q = parent.model.quantize(sender.value)
            parent.onChange(q)
        }

        @objc func handleCommit(_ sender: UISlider) {
            dragging = false
            emitStretch(0)
            guard !syncing else { return }
            if sender.isEnabled {
                let q = parent.model.quantize(sender.value)
                parent.onChange(q)
                parent.onCommit(q)
            }
            let controlled = parent.model.quantizedValue
            if abs(sender.value - controlled) > 1e-6 {
                syncing = true
                sender.value = controlled
                syncing = false
            }
        }

        @objc func handleCancel(_ sender: UISlider) {
            dragging = false
            emitStretch(0)
            guard !syncing else { return }
            let controlled = parent.model.quantizedValue
            if abs(sender.value - controlled) > 1e-6 {
                syncing = true
                sender.value = controlled
                syncing = false
            }
        }

        @objc func handleStretch(_ gr: UILongPressGestureRecognizer) {
            guard let slider = gr.view as? UISlider,
                  parent.model.isFluid,
                  slider.isEnabled,
                  slider.bounds.width > 0
            else {
                emitStretch(0)
                return
            }
            switch gr.state {
            case .began, .changed:
                let p = gr.location(in: slider)
                let w = Float(slider.bounds.width)
                let rtl = slider.effectiveUserInterfaceLayoutDirection == .rightToLeft
                let rawPos = rtl ? (w - Float(p.x)) : Float(p.x)
                let overscroll: Float = rawPos < 0 ? rawPos : (rawPos > w ? rawPos - w : 0)
                emitStretch(NvSliderModel.rubberBandStretch(overscrollPx: overscroll))
            case .ended, .cancelled, .failed:
                emitStretch(0)
            default:
                break
            }
        }
    }
}
#endif
