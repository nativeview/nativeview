package io.github.nativeview.location.example

import io.github.nativeview.hybrid.*

fun main() {
    // #region watch
    val client = LocationClient()
    if (client.authorizationStatus() == AuthorizationStatus.Granted) {
        val watchId = client.startWatch(
            WatchConfig(distanceFilterM = 25.0, minIntervalMs = 1000, timeoutMs = 10000,
                accuracy = Accuracy.Balanced, reserved0 = 0, reserved1 = 0, reserved2 = 0, reserved3 = 0)
        )
        client.stopWatch(watchId)
    }
    // #endregion watch
}
