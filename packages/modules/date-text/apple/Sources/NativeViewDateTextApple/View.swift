#if canImport(SwiftUI)
import SwiftUI

/// Standalone SwiftUI OS-live ticking date/countdown/timer component (zero `NvSurfaceController` or `AnyView` required).
public struct NvDateText: View {
    public nonisolated let model: NvDateTextModel

    /// Creates a standalone `NvDateText` directly from Unix epoch seconds.
    public nonisolated init(
        targetEpochS: Int64 = 0,
        startEpochS: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = ""
    ) {
        self.model = NvDateTextModel(
            startEpochS: startEpochS,
            targetEpochS: targetEpochS,
            mode: mode,
            fallback: fallback
        )
    }

    /// Creates a standalone `NvDateText` directly from Unix epoch milliseconds.
    public nonisolated init(
        targetEpochMs: Int64,
        startEpochMs: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = ""
    ) {
        self.model = NvDateTextModel(
            startEpochMs: startEpochMs,
            targetEpochMs: targetEpochMs,
            mode: mode,
            fallback: fallback
        )
    }

    /// Creates an `NvDateText` from a decoded `NvDateTextModel`.
    public nonisolated init(model: NvDateTextModel) {
        self.model = model
    }

    /// Creates an `NvDateText` from a generated `NvDateTextTables.DateText.Row`.
    public nonisolated init(row: NvDateTextTables.DateText.Row, fallback: String = "") {
        self.model = NvDateTextModel(row: row, fallback: fallback)
    }

    public var body: some View {
        switch model.resolvedPresentation {
        case let .timerInterval(range, countsDown):
            Text(timerInterval: range, countsDown: countsDown)
                .monospacedDigit()
        case let .styledDate(date, style):
            switch style {
            case .timer:
                Text(date, style: .timer)
                    .monospacedDigit()
            case .relative:
                Text(date, style: .relative)
                    .monospacedDigit()
            case .offset:
                Text(date, style: .offset)
                    .monospacedDigit()
            case .date:
                Text(date, style: .date)
            case .time:
                Text(date, style: .time)
                    .monospacedDigit()
            }
        case let .staticFallback(text):
            Text(text)
                .monospacedDigit()
        }
    }
}

/// Alias for `NvDateText` retained for WidgetKit / showcase call sites.
public typealias NvDateTextView = NvDateText
#endif
