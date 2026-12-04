import CoreGraphics
import Foundation
import NativeViewDateTextApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// SwiftUI `PaintComponent` leaf realizing `nv.date_text` nodes via `NvDateTextModel`
/// (`NativeViewDateTextApple`), honoring inherited `nv.typography` style and `cornerRadius`.
public final class NvDateTextPaintComponent: NvSwiftUIPaintComponent, Sendable {
    public var tableKey: Key64 { NvDateTextTables.DateText.key }

    /// Optional pinned wall-clock timestamp (Unix seconds) for deterministic rendering and tests.
    public let fixedNowEpochS: Int64?

    public init(fixedNowEpochS: Int64? = nil) {
        self.fixedNowEpochS = fixedNowEpochS
    }

    public func isTimeVarying(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        guard fixedNowEpochS == nil,
              let model = NvDateTextModel.decode(
                  table: table, row: rowIndex, resolveText: { tables.scene.text($0) }
              )
        else { return false }
        switch model.mode {
        case .timer, .boundedCountdown:
            return model.targetEpochS != 0 || model.startEpochS != 0
        case .relative, .offset:
            return model.targetEpochS != 0 || model.fallback.isEmpty
        case .time, .date:
            return false
        }
    }

    public func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        guard let model = NvDateTextModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let nowEpochS = fixedNowEpochS ?? Int64(Date().timeIntervalSince1970)
        let style = paintContext.tables.textStyle(paintContext.nodeIndex)

        if paintContext.cornerRadius > 0 {
            var clipped = context
            clipped.clip(to: Path(roundedRect: paintContext.rect, cornerRadius: paintContext.cornerRadius))
            Self.draw(model, at: nowEpochS, style: style, in: paintContext.rect, into: &clipped)
        } else {
            Self.draw(model, at: nowEpochS, style: style, in: paintContext.rect, into: &context)
        }
    }

    /// Paints a decoded `NvDateTextModel` formatted at `nowEpochS` directly into `rect`.
    public static func draw(
        _ model: NvDateTextModel,
        at nowEpochS: Int64,
        style: NvTextStyle,
        in rect: CGRect,
        into context: inout GraphicsContext
    ) {
        guard rect.width.isFinite, rect.height.isFinite, rect.width > 0, rect.height > 0 else { return }
        let text = model.formattedText(at: nowEpochS)
        guard !text.isEmpty else { return }

        let fontSize: CGFloat = (style.fontSize.isFinite && style.fontSize > 0) ? style.fontSize : 16.0
        var font = Font.system(size: fontSize, weight: NvSceneRenderer.swiftUIWeight(style.fontWeight)).monospacedDigit()
        if style.italic { font = font.italic() }
        let textColor = NvSceneRenderer.color(style.color) ?? Color(.sRGB, red: 0, green: 0, blue: 0, opacity: 1)

        let resolved = context.resolve(Text(text).font(font).foregroundColor(textColor))
        let measured = resolved.measure(in: rect.size)

        let dx: CGFloat
        switch style.align {
        case .center:
            dx = max(0, (rect.width - measured.width) * 0.5)
        case .right, .end:
            dx = max(0, rect.width - measured.width)
        case .left, .start, .justify:
            dx = 0
        }
        let dy = max(0, (rect.height - measured.height) * 0.5)
        var clipped = context
        clipped.clip(to: Path(rect))
        clipped.draw(
            resolved,
            in: CGRect(
                x: rect.minX + dx,
                y: rect.minY + dy,
                width: min(rect.width - dx, max(measured.width, 1)),
                height: min(rect.height - dy, max(measured.height, 1))
            )
        )
    }
}
