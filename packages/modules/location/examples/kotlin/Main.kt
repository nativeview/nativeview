package io.github.nativeview.location.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*

private class DemoLocationProvider : LocationProvider {
    private val watches = mutableMapOf<Int, WatchConfig>()
    private val regions = mutableMapOf<String, GeofenceRegion>()
    private var nextId = 1
    var stoppedWatch: WatchConfig? = null
        private set

    override fun authorizationStatus(surfaceToken: Long) = AuthorizationStatus.Granted

    override fun requestAuthorization(
        surfaceToken: Long,
        requestId: Long,
        always: Boolean,
        onDone: (Int, AuthorizationStatus?) -> Unit,
    ) = onDone(ModStatus.OK.code, authorizationStatus(surfaceToken))

    override fun currentPosition(
        surfaceToken: Long,
        requestId: Long,
        accuracy: Accuracy,
        timeoutMs: Int,
        onDone: (Int, LocationFix?) -> Unit,
    ) = onDone(ModStatus.OK.code, LocationFix(latitude = 52.52, longitude = 13.405, horizontalAccuracyM = 25.0))

    override fun startWatch(surfaceToken: Long, config: WatchConfig): Int {
        val id = nextId++
        watches[id] = config
        return id
    }

    override fun stopWatch(surfaceToken: Long, watchId: Int) {
        stoppedWatch = watches.remove(watchId)
    }

    override fun addGeofence(surfaceToken: Long, region: GeofenceRegion) {
        regions[region.id] = region
    }

    override fun removeGeofence(surfaceToken: Long, id: String) {
        regions.remove(id)
    }

    override fun reverseGeocode(
        surfaceToken: Long,
        requestId: Long,
        latitude: Double,
        longitude: Double,
        onDone: (Int, Placemark?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)
}

fun main() {
    val provider = DemoLocationProvider()
    NvServiceRegistry.registerProvider(LocationDirectConstants.SERVICE_ID, provider)
    try {
        // #region watch
        val client = LocationClient()
        if (client.authorizationStatus() == AuthorizationStatus.Granted) {
            val watchId = client.startWatch(
                WatchConfig(
                    distanceFilterM = 25.0,
                    minIntervalMs = 1_000,
                    timeoutMs = 10_000,
                    accuracy = Accuracy.Balanced,
                )
            )
            client.stopWatch(watchId)
        }
        // #endregion watch

        val watch = checkNotNull(provider.stoppedWatch)
        check(watch.accuracy == Accuracy.Balanced && watch.distanceFilterM == 25.0)
        check(watch.minIntervalMs == 1_000 && watch.timeoutMs == 10_000)
        println("Kotlin LocationClient example passed: stopped ${watch.accuracy} watch")
    } finally {
        NvServiceRegistry.clear()
    }
}
