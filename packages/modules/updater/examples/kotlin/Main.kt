package io.github.nativeview.updater.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.HybridRuntime.HostStatus
import io.github.nativeview.host.NvLocalEventHub
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

// The Rust-backed updater exposes an NvTransport client on the JVM.
private class DemoUpdaterTransport : NvTransport {
    private val events = NvLocalEventHub()
    private val release = UpdateInfo(
        updateId = "ota-2", version = "1.1.0", sequence = 2, downloadSizeBytes = 4096, providerId = "demo",
    )
    private var state = UpdateStateEvent(
        activeSlot = ActiveSlotInfo(slotName = "A", version = "1.0.0", sequence = 1, bootAttempts = 1),
    )

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        require(serviceId == UpdaterDirectConstants.SERVICE_ID)
        val reader = WireCodec.Reader(request)
        val reply = WireCodec.Writer()
        when (methodId) {
            UpdaterDirectConstants.METHOD_CURRENT_STATE -> state.encodeWire(reply)
            UpdaterDirectConstants.METHOD_MARK_HEALTHY -> {
                val slot = state.activeSlot.copy(healthy = true, bootAttempts = 0)
                state = state.copy(activeSlot = slot)
                slot.encodeWire(reply)
            }
            UpdaterDirectConstants.METHOD_CHECK -> {
                val options = UpdateCheckOptions.decodeWire(reader)
                val available = options.channel == "stable" && options.includeOta
                reply.putBool(available)
                if (available) {
                    state = state.copy(phase = UpdatePhase.Available, available = release)
                    release.encodeWire(reply)
                }
            }
            UpdaterDirectConstants.METHOD_DOWNLOAD -> {
                val update = checkNotNull(state.available)
                require(WireCodec.decodeRawStr(request) == update.updateId)
                val progress = UpdateProgress(
                    updateId = update.updateId,
                    phase = UpdatePhase.Downloading,
                    bytesDownloaded = update.downloadSizeBytes,
                    totalBytes = update.downloadSizeBytes,
                )
                UpdaterUpdateProgressEvent(progress).encodeWire(reply)
                events.emit(serviceId, UpdaterDirectConstants.EVENT_UPDATE_PROGRESS, 0, reply.toByteArray())
                state = state.copy(phase = UpdatePhase.ReadyToApply)
                return WireCodec.utf8BytesStrict("staged/${update.updateId}")
            }
            UpdaterDirectConstants.METHOD_APPLY -> {
                require(state.phase == UpdatePhase.ReadyToApply && reader.readStr() == state.available?.updateId)
                require(ApplyMode.fromRaw(reader.readU8()) == ApplyMode.OnNextRestart)
                state = state.copy(
                    phase = UpdatePhase.RestartRequired,
                    activeSlot = state.activeSlot.copy(pendingSlot = "B"),
                )
                state.encodeWire(reply)
            }
            else -> throw DirectException(HostStatus.UNSUPPORTED.code, "Unsupported updater method")
        }
        reader.requireEnd()
        return reply.toByteArray()
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(HostStatus.OK.code, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(serviceId: Int, listener: NvTransport.EventListener) =
        events.subscribeEvents(serviceId, listener)
}

// #region quickstart
suspend fun runUpdateCycle(updater: UpdaterClient) {
    // Confirm the current release booted cleanly.
    updater.markHealthy()

    val update = updater.check(
        UpdateCheckOptions(
            channel = "stable",
            force = false,
            includeOta = true,
            includeNative = true,
            allowPrerelease = false,
        ),
    ) ?: return

    updater.download(update.updateId)
    updater.apply(update.updateId, ApplyMode.OnNextRestart)
}
// #endregion quickstart

// #region events
suspend fun watchUpdateEvents(updater: UpdaterClient) = coroutineScope {
    launch {
        updater.updateProgress.collect { item ->
            val p = item.progress
            println("Downloading ${p.updateId}: ${p.bytesDownloaded} bytes")
        }
    }
    launch {
        updater.slotRolledBack.collect { item ->
            println("Rolled back to ${item.slot.slotName}: ${item.reason}")
        }
    }
}
// #endregion events

fun main() = runBlocking {
    NvServiceRegistry.setDefaultTransport(DemoUpdaterTransport())
    try {
        UpdaterClient().use { updater ->
            val events = launch(Dispatchers.Unconfined) { watchUpdateEvents(updater) }
            try {
                runUpdateCycle(updater)
                val state = updater.currentState()
                check(state.activeSlot.healthy && state.activeSlot.bootAttempts == 0)
                check(state.phase == UpdatePhase.RestartRequired && state.activeSlot.pendingSlot == "B")
                check(state.available?.version == "1.1.0")
                println("Kotlin UpdaterClient example passed: ${state.phase}")
            } finally {
                events.cancelAndJoin()
            }
        }
    } finally {
        NvServiceRegistry.clear()
    }
}
