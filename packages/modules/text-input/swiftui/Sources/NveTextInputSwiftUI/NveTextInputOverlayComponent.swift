import CNveAbi
import CoreGraphics
import Foundation
import NveHost
import NveSwiftUI
import NveTextInputApple
import SwiftUI

/// Decoded `nve.text_input` row with interaction disabled state (single-sourced from generated
/// `NveTextInputTables` and `NveTextInputApple` value sets).
public struct NveTextInputProps: Equatable, Sendable {
    public let value: String
    public let placeholder: String
    public let secure: Bool
    public let multiline: Bool
    public let readOnly: Bool
    public let disabled: Bool
    public let inputKind: NveTextInputApple.NveInputKind
    public let inputMode: NveTextInputApple.NveInputMode
    public let autofill: NveTextInputApple.NveAutofillHint?
    public let maxLength: Int
    public let valueGen: UInt32

    public init(
        value: String,
        placeholder: String,
        secure: Bool,
        multiline: Bool,
        readOnly: Bool,
        disabled: Bool,
        inputKind: NveTextInputApple.NveInputKind,
        inputMode: NveTextInputApple.NveInputMode = .text,
        autofill: NveTextInputApple.NveAutofillHint? = nil,
        maxLength: Int = 0,
        valueGen: UInt32 = 0
    ) {
        self.value = value
        self.placeholder = placeholder
        self.secure = secure
        self.multiline = multiline
        self.readOnly = readOnly
        self.disabled = disabled
        self.inputKind = inputKind
        self.inputMode = inputMode
        self.autofill = autofill
        self.maxLength = maxLength
        self.valueGen = valueGen
    }

    public var hintInput: NveTextInputHintInput {
        NveTextInputHintInput(
            inputKind: inputKind,
            inputMode: inputMode,
            autofill: autofill,
            secure: secure,
            multiline: multiline
        )
    }

    public static func decode(
        tables: NveRuntimeTables, table: TableReader, row: Int, nodeIndex: Int
    ) -> NveTextInputProps {
        let value = table.str(row, NveTextInputTables.TextInput.value).flatMap { tables.scene.text($0) } ?? ""
        let placeholder = table.str(row, NveTextInputTables.TextInput.placeholder).flatMap { tables.scene.text($0) } ?? ""
        let kindRaw = table.enumValue(row, NveTextInputTables.TextInput.inputKind) ?? 0
        let modeRaw = table.enumValue(row, NveTextInputTables.TextInput.inputMode) ?? 0
        let autofillRaw = table.enumValue(row, NveTextInputTables.TextInput.autofill)
        let inputKind = NveTextInputApple.NveInputKind(rawValue: kindRaw) ?? .text
        let rawSecure = table.bool(row, NveTextInputTables.TextInput.secure) == true
        let rawMultiline = table.bool(row, NveTextInputTables.TextInput.multiline) == true
        let secure = rawSecure || inputKind == .password
        let multiline = rawMultiline && !secure
        return NveTextInputProps(
            value: value,
            placeholder: placeholder,
            secure: secure,
            multiline: multiline,
            readOnly: table.bool(row, NveTextInputTables.TextInput.readOnly) == true,
            disabled: tables.isDisabled(nodeIndex),
            inputKind: inputKind,
            inputMode: NveTextInputApple.NveInputMode(rawValue: modeRaw) ?? .text,
            autofill: autofillRaw.flatMap(NveTextInputApple.NveAutofillHint.init(rawValue:)),
            maxLength: Int(table.u32(row, NveTextInputTables.TextInput.maxLength) ?? 0),
            valueGen: table.u32(row, NveTextInputTables.TextInput.valueGen) ?? 0
        )
    }
}

/// Mounted overlay descriptor for one live visible `nve.text_input` node in surface coordinates.
public struct NveTextInputDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NveTextInputProps
    public let style: NveTextStyle
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        props: NveTextInputProps,
        style: NveTextStyle,
        opacity: Double,
        accessibilityLabel: String,
        accessibilityHint: String?
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.props = props
        self.style = style
        self.opacity = opacity
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
    }
}

/// Deterministic identity for mounted overlays: toggles of `multiline` recreate `NSTextView`/
/// `UITextView` vs field; on macOS, `secure` toggles recreate `NSSecureTextField` vs `NSTextField`
/// (UIKit toggles `UITextField.isSecureTextEntry` in place without dismissing the keyboard).
private struct NveTextInputIdentity: Hashable {
    let nodeId: NodeId
    let multiline: Bool
    #if os(macOS)
    let secure: Bool
    #endif
}

/// Opt-in SwiftUI `NveSwiftUIOverlayComponent` realizing `nve.text_input` (`NveTextInputTables.TextInput.key`):
/// mounts native AppKit/UIKit editable inputs on macOS/iOS/visionOS, falls back to passive CoreText
/// canvas rendering on watchOS/tvOS or offscreen snapshots, and exposes VoiceOver accessibility.
public final class NveTextInputOverlayComponent: NveSwiftUIOverlayComponent, @unchecked Sendable {
    public init() {}

    public var tableKey: Key64 { NveTextInputTables.TextInput.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || (canImport(UIKit) && !os(watchOS) && !os(tvOS))
        return true
        #else
        return false
        #endif
    }

    public func makeDescriptor(
        tables: NveRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NveAnyOverlayDescriptor? {
        let contentFrame = tables.contentRect(nodeIndex, borderBox: borderBox)
        let contentClipped = visibleClip.map { contentFrame.intersection($0) } ?? contentFrame
        guard !contentClipped.isNull, contentClipped.width > 0, contentClipped.height > 0 else { return nil }
        let props = NveTextInputProps.decode(tables: tables, table: table, row: rowIndex, nodeIndex: nodeIndex)
        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let payload = NveTextInputDescriptor(
            id: nodeId,
            frame: contentFrame,
            visibleClip: visibleClip,
            props: props,
            style: tables.textStyle(nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11yLabel ?? props.placeholder,
            accessibilityHint: hint
        )
        return NveAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: contentFrame,
            visibleClip: visibleClip,
            opacity: opacity,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NveSwiftUIPaintContext, into context: inout GraphicsContext) {
        let input = NveTextInputProps.decode(
            tables: paintContext.tables,
            table: paintContext.table,
            row: paintContext.rowIndex,
            nodeIndex: paintContext.nodeIndex
        )
        let style = paintContext.tables.textStyle(paintContext.nodeIndex)
        let rect = paintContext.rect
        let baseColor = style.color ?? NveColor(Rgba(packed: 0xFF00_0000))!
        let text: String
        let fill: NveColor
        if !input.value.isEmpty {
            text = input.secure ? String(repeating: "\u{2022}", count: input.value.count) : input.value
            fill = baseColor
        } else if !input.placeholder.isEmpty {
            text = input.placeholder
            fill = NveColor(Rgba(
                r: UInt8(min(255, max(0, Int((baseColor.red * 255).rounded())))),
                g: UInt8(min(255, max(0, Int((baseColor.green * 255).rounded())))),
                b: UInt8(min(255, max(0, Int((baseColor.blue * 255).rounded())))),
                a: UInt8(min(255, max(1, Int((baseColor.alpha * 0.45 * 255).rounded()))))
            )) ?? baseColor
        } else {
            return
        }
        let padX = min(8, rect.width * 0.15)
        let inner = rect.insetBy(dx: padX, dy: 0)
        guard inner.width > 0, inner.height > 0 else { return }
        var spec = NveTypographySpec(textStyle: style)
        if !input.multiline {
            spec.whiteSpace = .noWrap
            spec.maxLines = 1
        }
        let measured = NveTypographyEngine.shared.measure(
            text: text, spec: spec, maxWidth: input.multiline ? inner.width : .infinity
        )
        let dy = !input.multiline && inner.height > measured.height ? (inner.height - measured.height) / 2 : 0
        let drawBox = CGRect(x: inner.minX, y: inner.minY + dy, width: inner.width, height: max(1, inner.height - dy))
        context.withCGContext { cg in
            NveTypographyEngine.shared.draw(text: text, spec: spec, color: fill, in: drawBox, into: cg)
        }
    }

    public func accessibilityInfo(
        tables: NveRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NveOverlayAccessibilityInfo? {
        let input = NveTextInputProps.decode(tables: tables, table: table, row: rowIndex, nodeIndex: nodeIndex)
        let value: String? = input.value.isEmpty
            ? nil
            : (input.secure ? String(repeating: "\u{2022}", count: input.value.count) : input.value)
        return NveOverlayAccessibilityInfo(
            role: .textField,
            label: input.placeholder,
            value: value,
            hint: input.placeholder.isEmpty ? nil : input.placeholder,
            isSecure: input.secure
        )
    }

    @MainActor
    public func makeView(descriptor: NveAnyOverlayDescriptor, controller: NveSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NveTextInputDescriptor.self) else {
            return AnyView(EmptyView())
        }
        #if os(macOS)
        let identity = NveTextInputIdentity(nodeId: desc.id, multiline: desc.props.multiline, secure: desc.props.secure)
        #else
        let identity = NveTextInputIdentity(nodeId: desc.id, multiline: desc.props.multiline)
        #endif
        return AnyView(
            NvePlatformTextInput(descriptor: desc, controller: controller)
                .id(identity)
        )
    }
}

public extension NveSceneStore {
    /// Returns every live visible `nve.text_input` overlay descriptor collected by a registered
    /// ``NveTextInputOverlayComponent`` in paint order with surface-space bounds.
    func textInputs() -> [NveTextInputDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NveTextInputDescriptor.self)
        }
    }

    /// Reads the latest app-published `nve.text_input.value` for `nodeId` (if still live).
    func textInputValue(for nodeId: NodeId) -> String? {
        withTables { tables -> String? in
            guard let index = tables.scene.index(of: nodeId),
                  let table = tables.scene.table(key: NveTextInputTables.TextInput.key),
                  let row = tables.row(table, index),
                  let span = table.str(row, NveTextInputTables.TextInput.value)
            else { return nil }
            return tables.scene.text(span) ?? ""
        } ?? nil
    }

    /// Reads the latest app-published `nve.text_input.value_gen` for `nodeId` (if still live).
    func textInputValueGen(for nodeId: NodeId) -> UInt32? {
        withTables { tables -> UInt32? in
            guard let index = tables.scene.index(of: nodeId),
                  let table = tables.scene.table(key: NveTextInputTables.TextInput.key),
                  let row = tables.row(table, index)
            else { return nil }
            return table.u32(row, NveTextInputTables.TextInput.valueGen) ?? 0
        } ?? nil
    }
}
