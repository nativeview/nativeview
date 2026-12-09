import CNvAbi
import CoreGraphics
import Foundation
import NativeViewButtonApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one live visible `nv.pressable` node in surface coordinates.
public struct NvPressableDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvPressableModel
    public let coreDisabled: Bool
    public let pointerEventsNone: Bool
    public let listensPress: Bool
    public let isFocusable: Bool
    public let opacity: Double
    public let ariaRole: NvAriaRole?
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvPressableModel,
        coreDisabled: Bool,
        pointerEventsNone: Bool = false,
        listensPress: Bool = true,
        isFocusable: Bool = true,
        opacity: Double = 1.0,
        ariaRole: NvAriaRole? = nil,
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
        self.pointerEventsNone = pointerEventsNone
        self.listensPress = listensPress
        self.isFocusable = isFocusable
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.ariaRole = ariaRole
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }

    /// `true` when user interaction must be blocked (`Pressable.disabled || loading || Interaction.disabled`).
    public var isDisabled: Bool { model.isEffectivelyDisabled || coreDisabled }

    /// `true` when pointer, tap, keyboard, or VoiceOver activation may dispatch `.press`.
    public var canActivate: Bool { !isDisabled && !pointerEventsNone }

    /// `true` when the pressable exposes the default button accessibility trait.
    public var exposesButtonTrait: Bool { ariaRole == nil || ariaRole == .button }
}

// MARK: - Scene Helpers

private func resolvePressablePointerEventsNone(tables: NvRuntimeTables, nodeIndex: Int) -> Bool {
    guard let interaction = tables.interaction else { return false }
    var cur = nodeIndex
    var depth = 0
    let cap = tables.scene.nodeCapacity
    while tables.scene.isLive(cur), depth < cap {
        if let row = tables.row(interaction, cur),
           let pe = interaction.enumValue(row, NvTables.Interaction.pointerEvents)
        {
            return pe == NvPointerEvents.none_.rawValue
        }
        guard let parent = tables.scene.row(cur)?.parentId,
              let next = tables.scene.index(of: parent),
              next != cur
        else { break }
        cur = next
        depth += 1
    }
    return false
}

private func collectPressableAccessibleText(
    tables: NvRuntimeTables,
    nodeIndex: Int,
    inheritedVisible: Bool,
    into out: inout String
) {
    guard !tables.isDisplayNone(nodeIndex) else { return }
    let a11y = tables.accessibility(nodeIndex)
    if a11y?.hidden == true { return }
    let visible: Bool = switch tables.visibility(nodeIndex) {
    case .visible: true
    case .hidden: false
    case .inherit: inheritedVisible
    }
    if visible,
       let chunk = (a11y?.label?.isEmpty == false ? a11y?.label : nil)
           ?? (tables.text(nodeIndex)?.isEmpty == false ? tables.text(nodeIndex) : nil)
    {
        if !out.isEmpty { out.append(" ") }
        out.append(chunk)
        return
    }
    for child in tables.paintOrderedChildren(nodeIndex) {
        collectPressableAccessibleText(tables: tables, nodeIndex: child, inheritedVisible: visible, into: &out)
    }
}

private func resolvePressableAccessibilityLabel(tables: NvRuntimeTables, nodeIndex: Int) -> String {
    if let explicit = tables.accessibility(nodeIndex)?.label, !explicit.isEmpty {
        return explicit
    }
    var derived = ""
    let inheritedVisible = tables.visibility(nodeIndex) != .hidden
    for child in tables.paintOrderedChildren(nodeIndex) {
        collectPressableAccessibleText(tables: tables, nodeIndex: child, inheritedVisible: inheritedVisible, into: &derived)
    }
    if derived.isEmpty, let ownText = tables.text(nodeIndex), !ownText.isEmpty {
        return ownText
    }
    return derived
}

// MARK: - SwiftUI Native Pressable View

private extension View {
    @ViewBuilder
    func applyPressableAccessibilityValue(_ value: String?) -> some View {
        if let value, !value.isEmpty {
            self.accessibilityValue(Text(value))
        } else {
            self
        }
    }

    @ViewBuilder
    func applyPressableAriaRole(_ role: NvAriaRole?) -> some View {
        if role == .link {
            self.accessibilityRemoveTraits(.isButton).accessibilityAddTraits(.isLink)
        } else if let role, role != .button {
            self.accessibilityRemoveTraits(.isButton)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyPressableFocusAndKeys(
        isFocusable: Bool,
        onActivate: @escaping @MainActor () -> Void
    ) -> some View {
        #if os(watchOS)
        self.focusable(isFocusable)
        #elseif os(iOS)
        if #available(iOS 17.0, *) {
            self
                .focusable(isFocusable)
                .onKeyPress(keys: [.return, .space]) { _ in
                    onActivate()
                    return .handled
                }
        } else {
            self
        }
        #else
        if #available(macOS 14.0, tvOS 17.0, visionOS 1.0, *) {
            self
                .focusable(isFocusable)
                .onKeyPress(keys: [.return, .space]) { _ in
                    onActivate()
                    return .handled
                }
        } else {
            self.focusable(isFocusable)
        }
        #endif
    }
}

internal struct NvSwiftUIPressableView: View {
    let descriptor: NvPressableDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchPressIfEnabled() {
        controller.dispatchOverlayPress(
            nodeId: descriptor.id,
            frame: descriptor.frame,
            enabled: descriptor.canActivate
        )
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame

        let nativePressable = Button {
            dispatchPressIfEnabled()
        } label: {
            Color.clear
                .frame(width: frame.width, height: frame.height)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .frame(width: frame.width, height: frame.height)
        .disabled(descriptor.isDisabled)
        .applyPressableFocusAndKeys(isFocusable: descriptor.isFocusable) {
            dispatchPressIfEnabled()
        }
        .nvOverlayAccessibility(label: descriptor.accessibilityLabel, hint: descriptor.accessibilityHint)
        .applyPressableAccessibilityValue(descriptor.accessibilityValue)
        .applyPressableAriaRole(descriptor.ariaRole)
        .accessibilityHidden(descriptor.accessibilityHidden)

        let content = ZStack {
            nativePressable
            if descriptor.isDisabled && !descriptor.pointerEventsNone {
                Color.clear.nvAbsorbDisabledHits(width: frame.width, height: frame.height)
            }
        }
        .allowsHitTesting(!descriptor.pointerEventsNone)

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                content
                    .offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing `nv.pressable`
/// (`NvButtonTables.Pressable.key`) nodes with an unstyled transparent native `SwiftUI.Button`
/// overlay that preserves canvas-painted backgrounds, borders, and arbitrary visual children while
/// enforcing `Pressable.disabled || loading || Interaction.disabled`, `pointer-events: none`
/// pass-through, focusability, keyboard activation (`Return`/`Space`), and button accessibility.
public final class NvPressableOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvButtonTables.Pressable.key }

    public var mountsNativeOverlays: Bool { true }

    public var paintsOwnChrome: Bool { false }

    public var rendersChildrenInOverlay: Bool { false }

    public var hasLeafMeasurer: Bool { false }

    public func makeDescriptor(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        guard let model = NvPressableModel.decode(table: table, row: rowIndex) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let ariaRole = a11y?.role
        let coreDisabled = tables.isSubtreeDisabled(nodeIndex)
        let effectiveDisabled = model.isEffectivelyDisabled || coreDisabled
        // Defer non-button ARIA trigger roles (tab, checkbox, switch, radio, menuitem, link, ...)
        // to the canvas accessibility + pointer pipeline unless disabled/loading (including
        // inherited Interaction.disabled) needs overlay hit absorption or busy state announcement.
        if let ariaRole, ariaRole != .button, !effectiveDisabled {
            return nil
        }

        let pointerEventsNone = resolvePressablePointerEventsNone(tables: tables, nodeIndex: nodeIndex)
        let isFocusable = !effectiveDisabled
            && !pointerEventsNone
            && tables.scene.facts.focusableAt(UInt32(nodeIndex)) != 0
        let listensPress = tables.hasInteractionEvent(nodeIndex, bit: InteractionEventId.press.eventBit)
        let label = resolvePressableAccessibilityLabel(tables: tables, nodeIndex: nodeIndex)
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil

        let payload = NvPressableDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: coreDisabled,
            pointerEventsNone: pointerEventsNone,
            listensPress: listensPress,
            isFocusable: isFocusable,
            opacity: opacity,
            ariaRole: ariaRole,
            accessibilityLabel: label,
            accessibilityHint: hint,
            accessibilityValue: explicitValue ?? (model.loading ? "busy" : nil),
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

    public func accessibilityInfo(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        guard let model = NvPressableModel.decode(table: table, row: rowIndex) else { return nil }
        let a11y = tables.accessibility(nodeIndex)
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: resolvePressableAccessibilityLabel(tables: tables, nodeIndex: nodeIndex),
            value: explicitValue ?? (model.loading ? "busy" : nil),
            hint: hint
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvPressableDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(NvSwiftUIPressableView(descriptor: desc, controller: controller).id(desc.id))
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.pressable` overlay descriptor collected by a registered
    /// ``NvPressableOverlayComponent`` in paint order with surface-space bounds.
    func pressables() -> [NvPressableDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvPressableDescriptor.self)
        }
    }
}
