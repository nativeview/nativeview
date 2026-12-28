package io.github.nativeview.sensors.example

import io.github.nativeview.hybrid.*

fun main() {
    // #region stream
    val client = SensorsClient()
    if (client.availability(SensorKind.Attitude) == SensorAvailability.Available) {
        val subId = client.subscribe(SensorKind.Attitude, 20)
        client.unsubscribe(subId)
    }
    // #endregion stream
}
