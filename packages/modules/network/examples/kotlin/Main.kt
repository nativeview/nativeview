package io.github.nativeview.network.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.*

private class DemoNetworkProvider : NetworkProvider {
    override fun status(surfaceToken: Long) = NetworkStatus(online = true, link = InterfaceType.Wifi)
}

fun main() {
    NvServiceRegistry.registerProvider(NetworkDirectConstants.SERVICE_ID, DemoNetworkProvider())
    try {
        // #region check
        val route = NetworkClient().status()
        val download = route.online && !route.constrained && !route.metered && !route.expensive
        // #endregion check

        check(download && route.link == InterfaceType.Wifi)
        println("Kotlin NetworkClient example passed: ${route.link}")
    } finally {
        NvServiceRegistry.clear()
    }
}
