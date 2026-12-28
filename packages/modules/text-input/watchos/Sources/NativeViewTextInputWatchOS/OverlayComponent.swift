import CNvAbi
import CoreGraphics
import CoreText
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
    public let rectQueryStart: UInt32
    public let rectQueryEnd: UInt32
    public let rectQueryGen: UInt32
    public let listensSelectionChange: Bool
    public let listensSelectionRect: Bool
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
        rectQueryStart: UInt32 = NvTextSelectionRect.liveQuerySentinel,
        rectQueryEnd: UInt32 = NvTextSelectionRect.liveQuerySentinel,
        rectQueryGen: UInt32 = 0,
        listensSelectionChange: Bool = false,
        listensSelectionRect: Bool = false,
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
        self.rectQueryStart = rectQueryStart
        self.rectQueryEnd = rectQueryEnd
        self.rectQueryGen = rectQueryGen
        self.listensSelectionChange = listensSelectionChange
        self.listensSelectionRect = listensSelectionRect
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
            rectQueryStart: table.u32(row, NvTextInputTables.TextInput.rectQueryStart) ?? NvTextSelectionRect.liveQuerySentinel,
            rectQueryEnd: table.u32(row, NvTextInputTables.TextInput.rectQueryEnd) ?? NvTextSelectionRect.liveQuerySentinel,
            rectQueryGen: table.u32(row, NvTextInputTables.TextInput.rectQueryGen) ?? 0,
            listensSelectionChange: table.hasEvent(
                row,
                eventsWord: NvTextInputTables.TextInput.eventsWord,
                bit: NvTextInputTables.TextInput.Listeners.selectionChange
            ),
            listensSelectionRect: table.hasEvent(
                row,
                eventsWord: NvTextInputTables.TextInput.eventsWord,
                bit: NvTextInputTables.TextInput.Listeners.selectionRect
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
    @State private var lastQueryGen: UInt32 = 0
    @State private var rectTracker = NvControlledSelectionRect()

    private static func utf8ByteToGraphemeCount(in text: String, byteOffset: Int) -> Int {
        let clamped = max(0, min(byteOffset, text.utf8.count))
        var bytes = 0
        var count = 0
        for ch in text {
            let n = ch.utf8.count
            if bytes + n > clamped { break }
            bytes += n
            count += 1
        }
        return count
    }

    @discardableResult
    private func emitFieldSelectionRect(queryGen: UInt32) -> Bool {
        let f = descriptor.frame
        guard f.width > 0, f.height > 0 else { return false }
        let raw = descriptor.props.value
        let shown = descriptor.props.secure ? String(repeating: "\u{2022}", count: raw.count) : raw
        let padX = min(8.0, f.width * 0.15)
        let inner = f.insetBy(dx: padX, dy: 0)
        let isLive = queryGen == 0 || descriptor.props.rectQueryStart == NvTextSelectionRect.liveQuerySentinel
        let endU8 = UInt32(raw.utf8.count)
        let loU8: UInt32
        let hiU8: UInt32
        if isLive {
            if descriptor.props.selectionGen != 0 {
                let s = min(descriptor.props.selectionStart, descriptor.props.selectionEnd)
                let e = max(descriptor.props.selectionStart, descriptor.props.selectionEnd)
                loU8 = min(s, endU8)
                hiU8 = min(e, endU8)
            } else {
                loU8 = endU8
                hiU8 = endU8
            }
        } else {
            let s = min(descriptor.props.rectQueryStart, descriptor.props.rectQueryEnd)
            let e = max(descriptor.props.rectQueryStart, descriptor.props.rectQueryEnd)
            loU8 = min(s, endU8)
            hiU8 = min(e, endU8)
        }
        let isRange = loU8 < hiU8
        let font = NvTypographyEngine.shared.font(
            size: descriptor.style.fontSize,
            weight: descriptor.style.fontWeight,
            italic: descriptor.style.italic,
            family: descriptor.style.fontFamily
        )
        var attrs: [NSAttributedString.Key: Any] = [:]
        if let font {
            attrs[kCTFontAttributeName as NSAttributedString.Key] = font
        }
        let attr = NSAttributedString(string: shown, attributes: attrs)
        let lo16 = descriptor.props.secure
            ? Self.utf8ByteToGraphemeCount(in: raw, byteOffset: Int(loU8))
            : NvTextSelection.utf8ByteToUtf16Offset(in: raw, byteOffset: Int(loU8))
        let hi16 = descriptor.props.secure
            ? Self.utf8ByteToGraphemeCount(in: raw, byteOffset: Int(hiU8))
            : NvTextSelection.utf8ByteToUtf16Offset(in: raw, byteOffset: Int(hiU8))
        var rawMinX: CGFloat = 0, rawMaxX: CGFloat = 2.0, rawMinY: CGFloat = 0, rawMaxY: CGFloat = 16.0
        var isRtl = false
        if descriptor.props.multiline && !shown.isEmpty {
            let fs = CTFramesetterCreateWithAttributedString(attr)
            let boxH: CGFloat = 100_000.0
            let path = CGPath(rect: CGRect(x: 0, y: 0, width: max(1.0, inner.width), height: boxH), transform: nil)
            let frame = CTFramesetterCreateFrame(fs, CFRange(location: 0, length: 0), path, nil)
            let lines = (CTFrameGetLines(frame) as? [CTLine]) ?? []
            var origins = [CGPoint](repeating: .zero, count: lines.count)
            CTFrameGetLineOrigins(frame, CFRange(location: 0, length: 0), &origins)
            var found = false
            for (idx, ctLine) in lines.enumerated() {
                let lr = CTLineGetStringRange(ctLine)
                let ls = lr.location, le = lr.location + lr.length
                var asc: CGFloat = 0, desc: CGFloat = 0, lead: CGFloat = 0
                _ = CTLineGetTypographicBounds(ctLine, &asc, &desc, &lead)
                let lh = max(1.0, asc + desc + lead)
                let topY = boxH - origins[idx].y - asc
                if isRange {
                    let a = max(lo16, ls), b = min(hi16, le)
                    if a >= b { continue }
                    let lx0 = origins[idx].x + CTLineGetOffsetForStringIndex(ctLine, a, nil)
                    let lx1 = origins[idx].x + CTLineGetOffsetForStringIndex(ctLine, b, nil)
                    if !found {
                        rawMinX = min(lx0, lx1); rawMaxX = max(lx0, lx1); rawMinY = topY; rawMaxY = topY + lh; found = true
                    } else {
                        rawMinX = min(rawMinX, min(lx0, lx1)); rawMaxX = max(rawMaxX, max(lx0, lx1))
                        rawMinY = min(rawMinY, topY); rawMaxY = max(rawMaxY, topY + lh)
                    }
                } else if (lo16 >= ls && lo16 < le) || (idx == lines.count - 1 && lo16 == le) {
                    let cx = origins[idx].x + CTLineGetOffsetForStringIndex(ctLine, lo16, nil)
                    rawMinX = cx; rawMaxX = cx + 2.0; rawMinY = topY; rawMaxY = topY + lh
                    if let runs = CTLineGetGlyphRuns(ctLine) as? [CTRun], let firstRun = runs.first {
                        isRtl = CTRunGetStatus(firstRun).contains(.rightToLeft)
                    }
                    found = true
                    break
                }
            }
            if !isRange && shown.hasSuffix("\n") && lo16 == shown.utf16.count, let lastLine = lines.last, let lastOrig = origins.last {
                var asc: CGFloat = 0, desc: CGFloat = 0, lead: CGFloat = 0
                _ = CTLineGetTypographicBounds(lastLine, &asc, &desc, &lead)
                let lh = max(1.0, asc + desc + lead)
                rawMinX = 0; rawMaxX = 2.0; rawMinY = boxH - lastOrig.y - asc + lh; rawMaxY = rawMinY + lh
            } else if !found, let firstLine = lines.first {
                var asc: CGFloat = 0, desc: CGFloat = 0, lead: CGFloat = 0
                _ = CTLineGetTypographicBounds(firstLine, &asc, &desc, &lead)
                rawMaxY = max(1.0, asc + desc + lead)
            }
        } else {
            let line = CTLineCreateWithAttributedString(attr)
            var asc: CGFloat = 0, desc: CGFloat = 0, lead: CGFloat = 0
            _ = CTLineGetTypographicBounds(line, &asc, &desc, &lead)
            let lineH = max(1.0, asc + desc + lead)
            let x0 = CTLineGetOffsetForStringIndex(line, lo16, nil)
            let x1 = isRange ? CTLineGetOffsetForStringIndex(line, hi16, nil) : x0 + 2.0
            if let runs = CTLineGetGlyphRuns(line) as? [CTRun], let firstRun = runs.first {
                isRtl = CTRunGetStatus(firstRun).contains(.rightToLeft)
            }
            let dy = !descriptor.props.multiline && inner.height > lineH ? (inner.height - lineH) * 0.5 : 0.0
            rawMinX = min(x0, x1); rawMaxX = max(x0, x1); rawMinY = dy; rawMaxY = dy + lineH
        }
        let absX0 = inner.minX + rawMinX, absX1 = inner.minX + rawMaxX
        let absY0 = inner.minY + rawMinY, absY1 = inner.minY + rawMaxY
        let clipped = absX0 < f.minX - 0.5 || absX1 > f.maxX + 0.5 || absY0 < f.minY - 0.5 || absY1 > f.maxY + 0.5
        let rx0 = max(f.minX, min(f.maxX, absX0)), rx1 = max(f.minX, min(f.maxX, absX1))
        let ry0 = max(f.minY, min(f.maxY, absY0)), ry1 = max(f.minY, min(f.maxY, absY1))
        let rect = NvTextSelectionRect(
            x: Float(rx0), y: Float(ry0), width: Float(isRange ? max(0.0, rx1 - rx0) : 2.0),
            height: Float(max(1.0, ry1 - ry0)), isRange: isRange, clipped: clipped,
            rtl: isRtl, composing: false, queryGen: queryGen
        )
        guard rectTracker.shouldEmit(rect) else { return true }
        let words = rect.encodePayload()
        return controller.dispatchBatch { batch in
            batch.pushTableEvent(
                table: NvTextInputTables.TextInput.key,
                surface: controller.surfaceId,
                node: descriptor.id.raw,
                timestamp: EventRecord.nowUs(),
                event: NvTextInputTables.TextInput.Event.selectionRect.rawValue,
                p0: words[0], p1: words[1], p2: words[2], p3: words[3], p4: words[4], p5: words[5]
            )
        }
    }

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
        .onChange(of: descriptor.props.rectQueryGen) { nextGen in
            if nextGen == 0 {
                lastQueryGen = 0
            } else if nextGen != lastQueryGen && emitFieldSelectionRect(queryGen: nextGen) {
                lastQueryGen = nextGen
            }
        }
        .onChange(of: descriptor.frame) { _ in
            let gen = descriptor.props.rectQueryGen
            if gen != 0 && gen != lastQueryGen {
                if emitFieldSelectionRect(queryGen: gen) { lastQueryGen = gen }
            } else if descriptor.props.listensSelectionRect {
                emitFieldSelectionRect(queryGen: 0)
            }
        }
        .onChange(of: descriptor.props.value) { _ in
            if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) }
        }
        .onChange(of: descriptor.props.selectionStart) { _ in
            if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) }
        }
        .onChange(of: descriptor.props.selectionEnd) { _ in
            if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) }
        }
        .onChange(of: descriptor.props.listensSelectionRect) { listening in
            if listening { emitFieldSelectionRect(queryGen: 0) } else { rectTracker.onUnsubscribed() }
        }
        .onAppear {
            let gen = descriptor.props.rectQueryGen
            if gen != 0 && gen != lastQueryGen {
                if emitFieldSelectionRect(queryGen: gen) { lastQueryGen = gen }
            } else if descriptor.props.listensSelectionRect {
                emitFieldSelectionRect(queryGen: 0)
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
