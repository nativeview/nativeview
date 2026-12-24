import Foundation
import NativeViewHost
import NativeViewSplashApple

func runQuickstart() throws -> SplashState {
    // #region quickstart
    let splash = SplashClient()
    try splash.preventAutoHide()
    if try splash.metrics().visible {
        try splash.hide(SplashExit(kind: .fade, durationMs: SplashAppleConfig.defaultExitDurationMs, scaleX1000: 1000))
    }
    let state = try splash.state()
    // #endregion quickstart
    return state
}

let host = AppleSplashHost(config: SplashAppleConfig(holdManual: true, hasSplash: true))
NvServiceRegistry.shared.registerProvider(host, for: SplashDirectConstants.serviceId)
defer { NvServiceRegistry.shared.unregisterProvider(for: SplashDirectConstants.serviceId) }

let state = try runQuickstart()
precondition(state == .hiding || state == .hidden)
print("Swift SplashClient example passed: \(state)")
