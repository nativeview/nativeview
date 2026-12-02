#if canImport(SwiftUI)
import SwiftUI

/// Concrete SwiftUI OS-live ticking text renderer for a decoded `NveDateTextModel` (zero `AnyView`).
public struct NveDateTextView: View {
    public nonisolated let model: NveDateTextModel

    public nonisolated init(model: NveDateTextModel) {
        self.model = model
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
#endif
