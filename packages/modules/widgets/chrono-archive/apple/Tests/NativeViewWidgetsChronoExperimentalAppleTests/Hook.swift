#if NV_WIDGETS_CHRONO_EXPERIMENTAL
import Foundation
import NativeViewWidgetsChronoExperimentalApple
import Testing

@Test func interceptorStatsStartAtZero() {
    let stats = NvChronoExperimentalHook.stats()
    #expect(stats.writeErrors == 0)
}
#endif
