import SwiftUI

/// Maps a horizontal drag position inside a scrubber track to a clamped detent index `0 ..< count`.
public func detentIndex(forX x: CGFloat, width: CGFloat, count: Int) -> Int {
    guard count > 1, width > 0 else { return 0 }
    let normalized = min(max(x / width, 0), 1)
    let raw = Int(floor(normalized * CGFloat(count)))
    return min(max(raw, 0), count - 1)
}

/// Fires a press-down haptic immediately on pointer down while avoiding a duplicate fire on
/// button release, yet still allowing keyboard / VoiceOver button activation to trigger once.
public struct PressDownTriggerGate: Sendable {
    private var isPressing = false
    private var firedOnPressDown = false

    public init() {}

    /// Marks the start of a pointer press and returns `true` once per press cycle.
    public mutating func beginPress() -> Bool {
        guard !isPressing else { return false }
        isPressing = true
        firedOnPressDown = true
        return true
    }

    /// Marks the end of the pointer gesture.
    public mutating func endPress() {
        isPressing = false
    }

    /// Clears a pending pointer-down suppression after a cancelled press (e.g. drag outside).
    public mutating func clearPendingClick() {
        if !isPressing {
            firedOnPressDown = false
        }
    }

    /// Returns `true` only when the button activated without a prior pointer-down trigger.
    public mutating func shouldTriggerOnClick() -> Bool {
        defer {
            isPressing = false
            firedOnPressDown = false
        }
        return !firedOnPressDown
    }
}

/// Interactive horizontal detent scrubber that fires immediately on press and on every detent
/// crossing while dragging, keeping finger contact on Force Touch trackpads continuous.
struct DetentScrubber: View {
    let count: Int
    let selectedDetent: Int
    let onSelect: (Int) -> Void

    @State private var lastDraggedDetent: Int?

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                RoundedRectangle(cornerRadius: 8)
                    .fill(Color.white.opacity(0.08))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8)
                            .strokeBorder(Color.white.opacity(0.14), lineWidth: 1)
                    )

                HStack(spacing: 4) {
                    ForEach(0..<max(count, 1), id: \.self) { detent in
                        let isSelected = detent == selectedDetent
                        Text("\(detent + 1)")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(isSelected ? .white : .white.opacity(0.7))
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .background(
                                RoundedRectangle(cornerRadius: 6)
                                    .fill(isSelected ? Color.teal : Color.clear)
                            )
                    }
                }
                .padding(3)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        let idx = detentIndex(forX: value.location.x, width: geo.size.width, count: count)
                        if lastDraggedDetent != idx {
                            lastDraggedDetent = idx
                            onSelect(idx)
                        }
                    }
                    .onEnded { _ in
                        lastDraggedDetent = nil
                    }
            )
        }
        .frame(height: 32)
        .frame(minWidth: 180)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Scroll Snap Detents")
        .accessibilityValue("Detent \(selectedDetent + 1) of \(count)")
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment:
                if selectedDetent + 1 < count {
                    onSelect(selectedDetent + 1)
                }
            case .decrement:
                if selectedDetent > 0 {
                    onSelect(selectedDetent - 1)
                }
            @unknown default:
                break
            }
        }
    }
}
