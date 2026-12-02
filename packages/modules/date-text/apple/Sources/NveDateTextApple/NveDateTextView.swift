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
        case let .styledDate(date, style):
            switch style {
            case .timer:
                Text(date, style: .timer)
            case .relative:
                Text(date, style: .relative)
            case .offset:
                Text(date, style: .offset)
            case .date:
                Text(date, style: .date)
            case .time:
                Text(date, style: .time)
            }
        case let .staticFallback(text):
            Text(text)
        }
    }
}
#endif
