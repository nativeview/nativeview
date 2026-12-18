import SwiftUI

/// A one-line status readout on a capsule tinted with `tint`.
public struct StatusPill: View {
    private let label: String
    private let tint: Color

    public init(_ label: String, tint: Color) {
        self.label = label
        self.tint = tint
    }

    public var body: some View {
        Text(label)
            .font(.caption.weight(.medium).monospacedDigit())
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(tint.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
    }
}

/// Whether the platform supports a capability: a green dot when it does, a grey one otherwise.
public struct CapabilityPill: View {
    private let title: String
    private let supported: Bool

    public init(_ title: String, _ supported: Bool) {
        self.title = title
        self.supported = supported
    }

    public var body: some View {
        HStack(spacing: 6) {
            Circle()
                .fill(supported ? Color.green : Color.secondary.opacity(0.4))
                .frame(width: 8, height: 8)
            Text(title)
                .font(.caption)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Color.secondary.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
    }
}

/// A selectable color swatch with its name; the selected one is outlined in the accent color.
/// `expand` stretches it to the width its container offers.
public struct SwatchButton: View {
    private let label: String
    private let color: Color
    private let selected: Bool
    private let expand: Bool
    private let action: () -> Void

    public init(_ label: String, color: Color, selected: Bool, expand: Bool = false, action: @escaping () -> Void) {
        self.label = label
        self.color = color
        self.selected = selected
        self.expand = expand
        self.action = action
    }

    public var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Circle()
                    .fill(color)
                    .overlay(Circle().strokeBorder(Color.primary.opacity(0.35), lineWidth: 1))
                    .frame(width: 12, height: 12)
                Text(label)
                    .font(.caption)
                    .lineLimit(1)
            }
            .frame(maxWidth: expand ? .infinity : nil, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(
                selected ? Color.accentColor.opacity(0.22) : Color.secondary.opacity(0.12),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(selected ? Color.accentColor : Color.clear, lineWidth: 1.5)
            )
        }
        .buttonStyle(.plain)
    }
}
