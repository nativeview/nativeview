#if canImport(SwiftUI)
import SwiftUI

/// Adaptive one-shot natural relative view: recomputes the exact delay to the next visible
/// boundary (minute -> hour -> local midnight -> New Year) and stops completely once static.
private struct AdaptiveNaturalDateText: View {
    let model: NvDateTextModel
    @State private var nowEpochS: Int64 = Int64(Date().timeIntervalSince1970)

    var body: some View {
        Text(model.formattedText(at: nowEpochS))
            .monospacedDigit()
            .task(id: "\(model.hashValue)-\(nowEpochS)") {
                let current = Int64(Date().timeIntervalSince1970)
                if current != nowEpochS { nowEpochS = current; return }
                guard let delay = model.nextNaturalChangeDelaySeconds(at: current) else { return }
                let clamped = min(delay, 86_400.0)
                try? await Task.sleep(nanoseconds: UInt64(clamped * 1_000_000_000.0))
                if !Task.isCancelled {
                    nowEpochS = Int64(Date().timeIntervalSince1970)
                }
            }
    }
}

/// Standalone SwiftUI OS-live ticking date/countdown/timer component (zero `NvSurfaceController` or `AnyView` required).
public struct NvDateText: View {
    public nonisolated let model: NvDateTextModel

    /// Creates a standalone `NvDateText` directly from Unix epoch seconds.
    public nonisolated init(
        targetEpochS: Int64 = 0,
        startEpochS: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = "",
        relativeStyle: NvDateTextTables.Values.RelativeTimestampStyle = .compact,
        timeZone: String = "",
        locale: String = ""
    ) {
        self.model = NvDateTextModel(
            startEpochS: startEpochS,
            targetEpochS: targetEpochS,
            mode: mode,
            fallback: fallback,
            relativeStyle: relativeStyle,
            timeZone: timeZone,
            locale: locale
        )
    }

    /// Creates a standalone `NvDateText` directly from Unix epoch milliseconds.
    public nonisolated init(
        targetEpochMs: Int64,
        startEpochMs: Int64 = 0,
        mode: NvDateTextTables.Values.DateTextMode = .timer,
        fallback: String = "",
        relativeStyle: NvDateTextTables.Values.RelativeTimestampStyle = .compact,
        timeZone: String = "",
        locale: String = ""
    ) {
        self.model = NvDateTextModel(
            startEpochMs: startEpochMs,
            targetEpochMs: targetEpochMs,
            mode: mode,
            fallback: fallback,
            relativeStyle: relativeStyle,
            timeZone: timeZone,
            locale: locale
        )
    }

    /// Creates an `NvDateText` from a decoded `NvDateTextModel`.
    public nonisolated init(model: NvDateTextModel) {
        self.model = model
    }

    /// Creates an `NvDateText` from a generated `NvDateTextTables.DateText.Row`.
    public nonisolated init(
        row: NvDateTextTables.DateText.Row,
        fallback: String = "",
        timeZone: String = "",
        locale: String = ""
    ) {
        self.model = NvDateTextModel(row: row, fallback: fallback, timeZone: timeZone, locale: locale)
    }

    @ViewBuilder
    private var content: some View {
        if model.mode == .relative && model.relativeStyle == .natural {
            AdaptiveNaturalDateText(model: model)
        } else {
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
                        .environment(\.timeZone, model.resolvedTimeZone)
                        .environment(\.locale, model.resolvedLocale)
                case .time:
                    Text(date, style: .time)
                        .monospacedDigit()
                        .environment(\.timeZone, model.resolvedTimeZone)
                        .environment(\.locale, model.resolvedLocale)
                }
            case let .staticFallback(text):
                Text(text)
                    .monospacedDigit()
            }
        }
    }

    public var body: some View {
        let tip = model.tooltipText
        if tip.isEmpty {
            content
        } else {
            content.help(tip)
        }
    }
}

/// Alias for `NvDateText` retained for WidgetKit / showcase call sites.
public typealias NvDateTextView = NvDateText
#endif
