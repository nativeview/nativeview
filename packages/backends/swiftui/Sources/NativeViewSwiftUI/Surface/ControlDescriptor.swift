#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import NativeViewHost
import SwiftUI

/// Decoded row of a form-control table (`nv.select`, `nv.stepper`, `nv.color_picker`, ...) that
/// a SwiftUI overlay mounts natively.
public protocol NvControlModel: Equatable, Sendable {
    /// The control's own `disabled` field.
    var disabled: Bool { get }
    /// The control's visible label, the fallback accessibility label.
    var label: String { get }
    /// `true` when the decoded row cannot be operated (for example an empty value range).
    var blocksInteraction: Bool { get }
}

public extension NvControlModel {
    var blocksInteraction: Bool { false }
}

/// Mounted overlay descriptor for one standalone visible form-control node in surface
/// coordinates: the decoded `model` plus the inherited interaction, box chrome, direction, and
/// accessibility every native control reads the same way.
public struct NvControlDescriptor<Model: NvControlModel>: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: Model
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let isRtl: Bool
    public let background: NvColor?
    public let resolvedBackground: Color?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: Model,
        coreDisabled: Bool,
        isRtl: Bool = false,
        background: NvColor? = nil,
        resolvedBackground: Color? = nil,
        borderColor: NvColor? = nil,
        borderWidth: CGFloat = 0,
        borderRadius: CGFloat = 0,
        opacity: Double = 1.0,
        accessibilityLabel: String = "",
        accessibilityHint: String? = nil,
        accessibilityValue: String? = nil,
        accessibilityHidden: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.model = model
        self.coreDisabled = coreDisabled
        self.isDisabled = model.disabled || coreDisabled || model.blocksInteraction
        self.isRtl = isRtl
        self.background = background
        self.resolvedBackground = resolvedBackground ?? NvSceneRenderer.color(background)
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.borderRadius = borderRadius
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }

    /// The type-erased overlay descriptor mounting `model` on node `nodeIndex`, reading its
    /// inherited `Interaction.disabled`, `Visual` chrome, layout direction, and `Accessibility`
    /// (an explicit label wins over `model.label`).
    public static func overlay(
        tableKey: Key64,
        tables: NvRuntimeTables,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double,
        model: Model
    ) -> NvAnyOverlayDescriptor {
        let a11y = tables.accessibility(nodeIndex)
        let payload = Self(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isSubtreeDisabled(nodeIndex),
            isRtl: tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl,
            background: tables.background(nodeIndex),
            resolvedBackground: NvSceneRenderer.resolveBackgroundColor(tables, nodeIndex),
            borderColor: tables.borderColor(nodeIndex),
            borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11y?.label.flatMap { $0.isEmpty ? nil : $0 } ?? model.label,
            accessibilityHint: a11y?.hint?.isEmpty == true ? nil : a11y?.hint,
            accessibilityValue: a11y?.value.flatMap { $0.isEmpty ? nil : $0 },
            accessibilityHidden: a11y?.hidden == true
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: opacity,
            payload: payload
        )
    }
}

/// The platform's current appearance, for canvas fallbacks painted outside a SwiftUI
/// `colorScheme` environment.
public enum NvSystemAppearance {
    /// `true` when the current drawing appearance (macOS) or trait collection (UIKit) is dark.
    public static func isDark() -> Bool {
        #if os(macOS)
        return NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        #elseif os(iOS) || os(tvOS) || os(visionOS)
        return UITraitCollection.current.userInterfaceStyle == .dark
        #else
        return false
        #endif
    }
}
