package io.github.nativeview.sensors.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*

private class DemoSensorsProvider : SensorsProvider {
    private val intervals = mutableMapOf<Int, Int>()
    private var nextId = 1
    var lastStoppedIntervalMs: Int? = null
        private set

    override fun capabilities(surfaceToken: Long) = SensorCapabilities(attitude = true)

    override fun availability(surfaceToken: Long, kind: SensorKind) =
        if (kind == SensorKind.Attitude) SensorAvailability.Available else SensorAvailability.Unsupported

    override fun requestPermission(
        surfaceToken: Long,
        requestId: Long,
        kind: SensorKind,
        onDone: (Int, SensorAvailability?) -> Unit,
    ) = onDone(ModStatus.OK.code, availability(surfaceToken, kind))

    override fun subscribe(surfaceToken: Long, kind: SensorKind, intervalMs: Int): Int {
        require(availability(surfaceToken, kind) == SensorAvailability.Available)
        val id = nextId++
        intervals[id] = intervalMs
        return id
    }

    override fun setInterval(surfaceToken: Long, subscriptionId: Int, intervalMs: Int) {
        require(subscriptionId in intervals)
        intervals[subscriptionId] = intervalMs
    }

    override fun unsubscribe(surfaceToken: Long, subscriptionId: Int) {
        lastStoppedIntervalMs = intervals.remove(subscriptionId)
    }
}

fun main() {
    val provider = DemoSensorsProvider()
    NvServiceRegistry.registerProvider(SensorsDirectConstants.SERVICE_ID, provider)
    try {
        // #region stream
        val client = SensorsClient()
        if (client.availability(SensorKind.Attitude) == SensorAvailability.Available) {
            val subId = client.subscribe(SensorKind.Attitude, 20)
            client.unsubscribe(subId)
        }
        // #endregion stream

        check(provider.lastStoppedIntervalMs == 20)
        check(client.availability(SensorKind.Pedometer) == SensorAvailability.Unsupported)
        println("Kotlin SensorsClient example passed: stopped ${provider.lastStoppedIntervalMs} ms subscription")
    } finally {
        NvServiceRegistry.clear()
    }
}
