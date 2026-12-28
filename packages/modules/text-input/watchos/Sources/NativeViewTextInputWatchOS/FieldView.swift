import CNvAbi
import CoreGraphics
import CoreText
import Foundation
import NativeViewHost
import NativeViewWatchOS
import NativeViewTextInputApple
import SwiftUI

/// Bridges watchOS/SwiftUI text-control key & submit actions to `NvSurfaceController` using
/// `NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT`, never swallowing keys while IME composes.
enum NvWatchTextInputKeyHandler {
    static func w3cCode(forKey key: String) -> String {
        if key == " " { return "Space" }
        if key.unicodeScalars.count == 1, let s = key.unicodeScalars.first, s.isASCII {
            let v = s.value
            if (0x41...0x5A).contains(v) || (0x61...0x7A).contains(v) { return "Key\(key.uppercased())" }
            if (0x30...0x39).contains(v) { return "Digit\(key)" }
        }
        return key
    }

    @discardableResult
    static func handleSubmit(
        controller: NvSurfaceController, nodeId: NodeId, value: String,
        disabled: Bool, composing: Bool = false, alreadyDispatchedKeyDown: Bool = false
    ) -> Bool {
        guard !disabled else { return false }
        if !alreadyDispatchedKeyDown && controller.dispatchKeyPreventDefault(
            nodeId: nodeId.raw, down: true, key: "Enter", code: "Enter", composing: composing
        ) { return true }
        controller.dispatchBatch { batch in
            batch.pushTableEventText(
                table: NvTextInputTables.TextInput.key, surface: controller.surfaceId, node: nodeId.raw,
                timestamp: EventRecord.nowUs(), event: NvTextInputTables.TextInput.Event.submit.rawValue, text: value
            )
        }
        return false
    }

    @discardableResult
    static func handleKey(
        controller: NvSurfaceController, nodeId: NodeId, down: Bool, key: String, code: String = "",
        flags: EventFlags = [], keyCode: UInt32 = 0, disabled: Bool = false, composing: Bool = false
    ) -> Bool {
        guard !disabled else { return false }
        let resolvedCode = code.isEmpty ? w3cCode(forKey: key) : code
        if controller.dispatchKeyPreventDefault(
            nodeId: nodeId.raw, down: down, key: key, code: resolvedCode, flags: flags, keyCode: keyCode, composing: composing
        ) { return true }
        guard down, !composing else { return false }
        return key == "Tab" && !flags.meta && !flags.ctrl && !flags.alt && controller.handleTabKey(reverse: flags.shift)
    }
}

struct NvWatchTextInputView: View {
    let descriptor: NvTextInputDescriptor
    let controller: NvSurfaceController
    @State private var lastQueryGen: UInt32 = 0
    @State private var rectTracker = NvControlledSelectionRect()
    @State private var returnForwardedByKeyPress = false

    private static func lineMetrics(_ line: CTLine) -> (asc: CGFloat, height: CGFloat) {
        var asc: CGFloat = 0, desc: CGFloat = 0, lead: CGFloat = 0
        _ = CTLineGetTypographicBounds(line, &asc, &desc, &lead)
        return (asc, max(1.0, asc + desc + lead))
    }

    private static func firstRunIsRtl(_ line: CTLine) -> Bool {
        (CTLineGetGlyphRuns(line) as? [CTRun])?.first.map { CTRunGetStatus($0).contains(.rightToLeft) } ?? false
    }

    private static func utf8ByteToGraphemeCount(in text: String, byteOffset: Int) -> Int {
        let clamped = max(0, min(byteOffset, text.utf8.count))
        var bytes = 0, count = 0
        for ch in text {
            let n = ch.utf8.count
            if bytes + n > clamped { break }
            bytes += n; count += 1
        }
        return count
    }

    @discardableResult
    private func emitFieldSelectionRect(queryGen: UInt32) -> Bool {
        let f = descriptor.frame
        guard f.width > 0, f.height > 0 else { return false }
        let raw = descriptor.props.value
        let shown = descriptor.props.secure ? String(repeating: "\u{2022}", count: raw.count) : raw
        let inner = f.insetBy(dx: min(8.0, f.width * 0.15), dy: 0)
        let isLive = queryGen == 0 || descriptor.props.rectQueryStart == NvTextSelectionRect.liveQuerySentinel
        let endU8 = UInt32(raw.utf8.count)
        let (loU8, hiU8): (UInt32, UInt32) = isLive
            ? (descriptor.props.selectionGen != 0
                ? (min(min(descriptor.props.selectionStart, descriptor.props.selectionEnd), endU8),
                   min(max(descriptor.props.selectionStart, descriptor.props.selectionEnd), endU8))
                : (endU8, endU8))
            : (min(min(descriptor.props.rectQueryStart, descriptor.props.rectQueryEnd), endU8),
               min(max(descriptor.props.rectQueryStart, descriptor.props.rectQueryEnd), endU8))
        let isRange = loU8 < hiU8
        let font = NvTypographyEngine.shared.font(
            size: descriptor.style.fontSize, weight: descriptor.style.fontWeight,
            italic: descriptor.style.italic, family: descriptor.style.fontFamily
        )
        let attrs: [NSAttributedString.Key: Any] = font.map { [kCTFontAttributeName as NSAttributedString.Key: $0] } ?? [:]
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
                let (asc, lh) = Self.lineMetrics(ctLine), topY = boxH - origins[idx].y - asc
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
                    isRtl = Self.firstRunIsRtl(ctLine); found = true; break
                }
            }
            if !isRange && shown.hasSuffix("\n") && lo16 == shown.utf16.count, let lastLine = lines.last, let lastOrig = origins.last {
                let (asc, lh) = Self.lineMetrics(lastLine)
                rawMinX = 0; rawMaxX = 2.0; rawMinY = boxH - lastOrig.y - asc + lh; rawMaxY = rawMinY + lh
            } else if !found, let firstLine = lines.first { rawMaxY = Self.lineMetrics(firstLine).height }
        } else {
            let line = CTLineCreateWithAttributedString(attr), lineH = Self.lineMetrics(line).height
            let x0 = CTLineGetOffsetForStringIndex(line, lo16, nil)
            let x1 = isRange ? CTLineGetOffsetForStringIndex(line, hi16, nil) : x0 + 2.0
            isRtl = Self.firstRunIsRtl(line)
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
                table: NvTextInputTables.TextInput.key, surface: controller.surfaceId,
                node: descriptor.id.raw, timestamp: EventRecord.nowUs(),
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
                    ? String(next.prefix(descriptor.props.maxLength)) : next
                controller.dispatchBatch { batch in
                    batch.pushTableEventText(
                        table: NvTextInputTables.TextInput.key, surface: controller.surfaceId,
                        node: descriptor.id.raw, timestamp: EventRecord.nowUs(),
                        event: NvTextInputTables.TextInput.Event.change.rawValue, text: clamped
                    )
                }
            }
        )
    }

    private var prompt: Text? {
        descriptor.props.placeholderColorRgba.map { packed in
            let rgba = Rgba(packed: packed)
            return Text(descriptor.props.placeholder).foregroundColor(
                Color(.sRGB, red: Double(rgba.r) / 255, green: Double(rgba.g) / 255, blue: Double(rgba.b) / 255, opacity: Double(rgba.a) / 255)
            )
        }
    }

    private func syncRectIfNeeded() {
        let gen = descriptor.props.rectQueryGen
        if gen != 0 && gen != lastQueryGen {
            if emitFieldSelectionRect(queryGen: gen) { lastQueryGen = gen }
        } else if descriptor.props.listensSelectionRect {
            emitFieldSelectionRect(queryGen: 0)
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
            let skipKeyDown = returnForwardedByKeyPress
            returnForwardedByKeyPress = false
            NvWatchTextInputKeyHandler.handleSubmit(
                controller: controller, nodeId: descriptor.id,
                value: descriptor.props.value, disabled: descriptor.props.disabled,
                alreadyDispatchedKeyDown: skipKeyDown
            )
        }
        .nvTextInputHardwareKey(
            controller: controller, nodeId: descriptor.id,
            disabled: descriptor.props.disabled, returnForwarded: $returnForwardedByKeyPress
        )
        .onChange(of: descriptor.props.rectQueryGen) { nextGen in
            if nextGen == 0 { lastQueryGen = 0 }
            else if nextGen != lastQueryGen && emitFieldSelectionRect(queryGen: nextGen) { lastQueryGen = nextGen }
        }
        .onChange(of: descriptor.frame) { _ in syncRectIfNeeded() }
        .onChange(of: descriptor.props.value) { _ in if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) } }
        .onChange(of: descriptor.props.selectionStart) { _ in if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) } }
        .onChange(of: descriptor.props.selectionEnd) { _ in if descriptor.props.listensSelectionRect { emitFieldSelectionRect(queryGen: 0) } }
        .onChange(of: descriptor.props.listensSelectionRect) { if $0 { emitFieldSelectionRect(queryGen: 0) } else { rectTracker.onUnsubscribed() } }
        .onAppear { syncRectIfNeeded() }
        .onDisappear { returnForwardedByKeyPress = false }
        .accessibilityLabel(descriptor.accessibilityLabel)
    }
}

private extension View {
    @ViewBuilder
    func nvTextInputHardwareKey(controller: NvSurfaceController, nodeId: NodeId, disabled: Bool, returnForwarded: Binding<Bool>) -> some View {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        if #available(macOS 14.0, iOS 17.0, tvOS 17.0, visionOS 1.0, *) {
            self.onKeyPress(phases: .all) { press in
                let key: String = switch press.key {
                case .tab: "Tab"; case .return: "Enter"; case .escape: "Escape"
                case .delete: "Backspace"; case .deleteForward: "Delete"
                case .leftArrow: "ArrowLeft"; case .rightArrow: "ArrowRight"
                case .upArrow: "ArrowUp"; case .downArrow: "ArrowDown"
                case .home: "Home"; case .end: "End"
                default: press.characters
                }
                guard !key.isEmpty else { return .ignored }
                let down = press.phase != .up
                let flags = EventFlags.fromModifiers(
                    meta: press.modifiers.contains(.command), ctrl: press.modifiers.contains(.control),
                    shift: press.modifiers.contains(.shift), alt: press.modifiers.contains(.option), repeat: press.phase == .repeat
                )
                let handled = NvWatchTextInputKeyHandler.handleKey(
                    controller: controller, nodeId: nodeId, down: down, key: key,
                    code: NvWatchTextInputKeyHandler.w3cCode(forKey: key), flags: flags, disabled: disabled
                )
                if key == "Enter" {
                    returnForwarded.wrappedValue = down && !handled && !disabled && !flags.meta && !flags.ctrl && !flags.alt && !flags.shift
                }
                return handled ? .handled : .ignored
            }
        } else { self }
        #else
        self
        #endif
    }
}
