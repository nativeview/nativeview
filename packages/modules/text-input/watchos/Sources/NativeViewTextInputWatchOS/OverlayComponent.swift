import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewWatchOS
import NativeViewTextInputApple
import SwiftUI

/// Decoded `nv.text_input` row with interaction disabled state (single-sourced from generated
/// `NvTextInputTables` and `NativeViewTextInputApple` value sets).
public struct NvTextInputProps: Equatable, Sendable {
    public let value: String
    public let placeholder: String
    public let secure: Bool
    public let multiline: Bool
    public let readOnly: Bool
    public let disabled: Bool
    public let inputKind: NativeViewTextInputApple.NvInputKind
    public let inputMode: NativeViewTextInputApple.NvInputMode
    public let autofill: NativeViewTextInputApple.NvAutofillHint?
    public let maxLength: Int
    public let valueGen: UInt32
    public let spansResourceId: UInt32
    public let conversationContextResourceId: UInt32
    public let selectionStart: UInt32
    public let selectionEnd: UInt32
    public let selectionGen: UInt32
    public let listensSelectionChange: Bool
    public let placeholderColorRgba: UInt32?

    public init(
        value: String,
        placeholder: String,
        secure: Bool,
        multiline: Bool,
        readOnly: Bool,
        disabled: Bool,
        inputKind: NativeViewTextInputApple.NvInputKind,
        inputMode: NativeViewTextInputApple.NvInputMode = .text,
        autofill: NativeViewTextInputApple.NvAutofillHint? = nil,
        maxLength: Int = 0,
        valueGen: UInt32 = 0,
        spansResourceId: UInt32 = 0,
        conversationContextResourceId: UInt32 = 0,
        selectionStart: UInt32 = 0,
        selectionEnd: UInt32 = 0,
        selectionGen: UInt32 = 0,
        listensSelectionChange: Bool = false,
        placeholderColorRgba: UInt32? = nil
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
        self.spansResourceId = secure ? 0 : spansResourceId
        self.conversationContextResourceId = secure ? 0 : conversationContextResourceId
        self.selectionStart = selectionStart
        self.selectionEnd = selectionEnd
        self.selectionGen = selectionGen
        self.listensSelectionChange = listensSelectionChange
        self.placeholderColorRgba = placeholderColorRgba
    }

    public var hintInput: NvTextInputHintInput {
        NvTextInputHintInput(
            inputKind: inputKind,
            inputMode: inputMode,
            autofill: autofill,
            secure: secure,
            multiline: multiline
        )
    }

    public static func decode(
        tables: NvRuntimeTables, table: TableReader, row: Int, nodeIndex: Int
    ) -> NvTextInputProps {
        let value = table.str(row, NvTextInputTables.TextInput.value).flatMap { tables.scene.text($0) } ?? ""
        let placeholder = table.str(row, NvTextInputTables.TextInput.placeholder).flatMap { tables.scene.text($0) } ?? ""
        let kindRaw = table.enumValue(row, NvTextInputTables.TextInput.inputKind) ?? 0
        let modeRaw = table.enumValue(row, NvTextInputTables.TextInput.inputMode) ?? 0
        let autofillRaw = table.enumValue(row, NvTextInputTables.TextInput.autofill)
        let inputKind = NativeViewTextInputApple.NvInputKind(rawValue: kindRaw) ?? .text
        let rawSecure = table.bool(row, NvTextInputTables.TextInput.secure) == true
        let rawMultiline = table.bool(row, NvTextInputTables.TextInput.multiline) == true
        let secure = rawSecure || inputKind == .password
        let multiline = rawMultiline && !secure
        return NvTextInputProps(
            value: value,
            placeholder: placeholder,
            secure: secure,
            multiline: multiline,
            readOnly: table.bool(row, NvTextInputTables.TextInput.readOnly) == true,
            disabled: tables.isDisabled(nodeIndex),
            inputKind: inputKind,
            inputMode: NativeViewTextInputApple.NvInputMode(rawValue: modeRaw) ?? .text,
            autofill: autofillRaw.flatMap(NativeViewTextInputApple.NvAutofillHint.init(rawValue:)),
            maxLength: Int(table.u32(row, NvTextInputTables.TextInput.maxLength) ?? 0),
            valueGen: table.u32(row, NvTextInputTables.TextInput.valueGen) ?? 0,
            spansResourceId: secure ? 0 : (table.resource(row, NvTextInputTables.TextInput.spans) ?? 0),
            conversationContextResourceId: secure
                ? 0
                : (table.resource(row, NvTextInputTables.TextInput.conversationContext) ?? 0),
            selectionStart: table.u32(row, NvTextInputTables.TextInput.selectionStart) ?? 0,
            selectionEnd: table.u32(row, NvTextInputTables.TextInput.selectionEnd) ?? 0,
            selectionGen: table.u32(row, NvTextInputTables.TextInput.selectionGen) ?? 0,
            listensSelectionChange: table.hasEvent(
                row,
                eventsWord: NvTextInputTables.TextInput.eventsWord,
                bit: NvTextInputTables.TextInput.Listeners.selectionChange
            ),
            placeholderColorRgba: table.u32(row, NvTextInputTables.TextInput.placeholderColor)
        )
    }
}

/// Mounted overlay descriptor for one live visible `nv.text_input` node in surface coordinates.
public struct NvTextInputDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let props: NvTextInputProps
    public let style: NvTextStyle
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    /// Resolved `nv.res.text_input_spans` payload included in descriptor equality so in-place
    /// flat-resource mutations under the same `spansResourceId` trigger SwiftUI updates (#6).
    public let spans: NvTextInputSpans?
    /// Resolved `nv.res.conversation_context` payload (always `nil` on password fields).
    public let conversationContext: NvConversationContext?

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        props: NvTextInputProps,
        style: NvTextStyle,
        opacity: Double,
        accessibilityLabel: String,
        accessibilityHint: String?,
        spans: NvTextInputSpans? = nil,
        conversationContext: NvConversationContext? = nil
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.props = props
        self.style = style
        self.opacity = opacity
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.spans = props.secure ? nil : spans
        self.conversationContext = props.secure ? nil : conversationContext
    }

    /// Content rect inside the clipped overlay host view's coordinate space.
    var contentRectInClip: CGRect {
        let outer = visibleClip.map { frame.intersection($0) } ?? frame
        let offset = CGPoint(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
        return CGRect(origin: offset, size: frame.size)
    }
}

/// Opt-in watchOS `NvSwiftUIOverlayComponent` realizing `nv.text_input`
/// (`NvTextInputTables.TextInput.key`): mounts pure SwiftUI `TextField` / `SecureField`, paints
/// CoreText canvas fallback on offscreen snapshots, and exposes VoiceOver accessibility.
public final class NvTextInputOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvTextInputTables.TextInput.key }

    public var mountsNativeOverlays: Bool { true }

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
        let contentFrame = tables.contentRect(nodeIndex, borderBox: borderBox)
        let contentClipped = visibleClip.map { contentFrame.intersection($0) } ?? contentFrame
        guard !contentClipped.isNull, contentClipped.width > 0, contentClipped.height > 0 else { return nil }
        let props = NvTextInputProps.decode(tables: tables, table: table, row: rowIndex, nodeIndex: nodeIndex)
        let resolvedSpans: NvTextInputSpans? = {
            guard !props.secure, props.spansResourceId != 0,
                  let bytes = tables.flatResource(props.spansResourceId, kind: NvTextInputTables.TextInput.spansResourceKind),
                  let decoded = NvTextInputSpans.decode(bytes),
                  !decoded.spans.isEmpty
            else { return nil }
            return decoded
        }()
        let resolvedConversationContext: NvConversationContext? = {
            guard !props.secure, props.conversationContextResourceId != 0,
                  let bytes = tables.flatResource(
                      props.conversationContextResourceId,
                      kind: NvTextInputTables.TextInput.conversationContextResourceKind
                  )
            else { return nil }
            return NvConversationContext.decode(bytes)
        }()
        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let payload = NvTextInputDescriptor(
            id: nodeId,
            frame: contentFrame,
            visibleClip: visibleClip,
            props: props,
            style: tables.textStyle(nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11yLabel ?? props.placeholder,
            accessibilityHint: hint,
            spans: resolvedSpans,
            conversationContext: resolvedConversationContext
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: contentFrame,
            visibleClip: visibleClip,
            opacity: opacity,
            payload: payload
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let input = NvTextInputProps.decode(
            tables: paintContext.tables,
            table: paintContext.table,
            row: paintContext.rowIndex,
            nodeIndex: paintContext.nodeIndex
        )
        let style = paintContext.tables.textStyle(paintContext.nodeIndex)
        let rect = paintContext.rect
        let baseColor = style.color ?? NvColor(Rgba(packed: 0xFF00_0000))!
        let text: String
        let fill: NvColor
        if !input.value.isEmpty {
            text = input.secure ? String(repeating: "\u{2022}", count: input.value.count) : input.value
            fill = baseColor
        } else if !input.placeholder.isEmpty {
            text = input.placeholder
            if let packed = input.placeholderColorRgba {
                guard let color = NvColor(Rgba(packed: packed)) else { return }
                fill = color
            } else {
                fill = NvColor(Rgba(
                    r: UInt8(min(255, max(0, Int((baseColor.red * 255).rounded())))),
                    g: UInt8(min(255, max(0, Int((baseColor.green * 255).rounded())))),
                    b: UInt8(min(255, max(0, Int((baseColor.blue * 255).rounded())))),
                    a: UInt8(min(255, max(1, Int((baseColor.alpha * 0.45 * 255).rounded()))))
                )) ?? baseColor
            }
        } else {
            return
        }
        let padX = min(8, rect.width * 0.15)
        let inner = rect.insetBy(dx: padX, dy: 0)
        guard inner.width > 0, inner.height > 0 else { return }
        var spec = NvTypographySpec(textStyle: style)
        if !input.multiline {
            spec.whiteSpace = .noWrap
            spec.maxLines = 1
        }
        let measured = NvTypographyEngine.shared.measure(
            text: text, spec: spec, maxWidth: input.multiline ? inner.width : .infinity
        )
        let dy = !input.multiline && inner.height > measured.height ? (inner.height - measured.height) / 2 : 0
        let drawBox = CGRect(x: inner.minX, y: inner.minY + dy, width: inner.width, height: max(1, inner.height - dy))
        context.withCGContext { cg in
            NvTypographyEngine.shared.draw(text: text, spec: spec, color: fill, in: drawBox, into: cg)
        }
    }

    public func accessibilityInfo(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        let input = NvTextInputProps.decode(tables: tables, table: table, row: rowIndex, nodeIndex: nodeIndex)
        let value: String? = input.value.isEmpty
            ? nil
            : (input.secure ? String(repeating: "\u{2022}", count: input.value.count) : input.value)
        return NvOverlayAccessibilityInfo(
            role: .textField,
            label: input.placeholder,
            value: value,
            hint: input.placeholder.isEmpty ? nil : input.placeholder,
            isSecure: input.secure
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvTextInputDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(
            NvWatchTextInputView(descriptor: desc, controller: controller)
                .id(desc.id)
        )
    }
}

private struct NvWatchTextInputView: View {
    let descriptor: NvTextInputDescriptor
    let controller: NvSurfaceController

    private var binding: Binding<String> {
        Binding(
            get: { descriptor.props.value },
            set: { next in
                guard !descriptor.props.readOnly, !descriptor.props.disabled else { return }
                let clamped = descriptor.props.maxLength > 0 && next.count > descriptor.props.maxLength
                    ? String(next.prefix(descriptor.props.maxLength))
                    : next
                controller.dispatchBatch { batch in
                    batch.pushTableEventText(
                        table: NvTextInputTables.TextInput.key,
                        surface: controller.surfaceId,
                        node: descriptor.id.raw,
                        timestamp: EventRecord.nowUs(),
                        event: NvTextInputTables.TextInput.Event.change.rawValue,
                        text: clamped
                    )
                }
            }
        )
    }

    /// Styled prompt when the app sets `placeholder_color`; `nil` keeps the system prompt color.
    private var prompt: Text? {
        descriptor.props.placeholderColorRgba.map { packed in
            let rgba = Rgba(packed: packed)
            return Text(descriptor.props.placeholder).foregroundColor(Color(
                .sRGB,
                red: Double(rgba.r) / 255,
                green: Double(rgba.g) / 255,
                blue: Double(rgba.b) / 255,
                opacity: Double(rgba.a) / 255
            ))
        }
    }

    var body: some View {
        Group {
            if descriptor.props.secure {
                SecureField(descriptor.props.placeholder, text: binding, prompt: prompt)
            } else {
                TextField(descriptor.props.placeholder, text: binding, prompt: prompt)
            }
        }
        .disabled(descriptor.props.disabled || descriptor.props.readOnly)
        .onSubmit {
            guard !descriptor.props.disabled else { return }
            controller.dispatchBatch { batch in
                batch.pushTableEventText(
                    table: NvTextInputTables.TextInput.key,
                    surface: controller.surfaceId,
                    node: descriptor.id.raw,
                    timestamp: EventRecord.nowUs(),
                    event: NvTextInputTables.TextInput.Event.submit.rawValue,
                    text: descriptor.props.value
                )
            }
        }
        .accessibilityLabel(descriptor.accessibilityLabel)
    }
}

public extension NvSceneStore {
    /// Returns every live visible `nv.text_input` overlay descriptor collected by a registered
    /// ``NvTextInputOverlayComponent`` in paint order with surface-space bounds.
    func textInputs() -> [NvTextInputDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvTextInputDescriptor.self)
        }
    }

    /// Reads the latest app-published `nv.text_input.value` for `nodeId` (if still live).
    func textInputValue(for nodeId: NodeId) -> String? {
        withTables { tables -> String? in
            guard let index = tables.scene.index(of: nodeId),
                  let table = tables.scene.table(key: NvTextInputTables.TextInput.key),
                  let row = tables.row(table, index),
                  let span = table.str(row, NvTextInputTables.TextInput.value)
            else { return nil }
            return tables.scene.text(span) ?? ""
        } ?? nil
    }

    /// Reads the latest app-published `nv.text_input.value_gen` for `nodeId` (if still live).
    func textInputValueGen(for nodeId: NodeId) -> UInt32? {
        withTables { tables -> UInt32? in
            guard let index = tables.scene.index(of: nodeId),
                  let table = tables.scene.table(key: NvTextInputTables.TextInput.key),
                  let row = tables.row(table, index)
            else { return nil }
            return table.u32(row, NvTextInputTables.TextInput.valueGen) ?? 0
        } ?? nil
    }

    /// Reads the latest app-published `(selection, selection_gen)` for `nodeId` (if still live).
    func textInputSelection(for nodeId: NodeId) -> (selection: NvTextSelection, selectionGen: UInt32)? {
        withTables { tables -> (NvTextSelection, UInt32)? in
            guard let index = tables.scene.index(of: nodeId),
                  let table = tables.scene.table(key: NvTextInputTables.TextInput.key),
                  let row = tables.row(table, index)
            else { return nil }
            let start = table.u32(row, NvTextInputTables.TextInput.selectionStart) ?? 0
            let end = table.u32(row, NvTextInputTables.TextInput.selectionEnd) ?? 0
            let gen = table.u32(row, NvTextInputTables.TextInput.selectionGen) ?? 0
            return (NvTextSelection(anchor: start, focus: end), gen)
        } ?? nil
    }
}
