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
        activeSlot = ActiveSlotInfo(slotName = "a", version = "1.0.0", sequence = 1, bootAttempts = 1),
    )
        set(value) {
            if (value == field) return
            field = value
            val payload = WireCodec.Writer()
            UpdaterUpdateStateChangedEvent(value).encodeWire(payload)
            events.emit(UpdaterDirectConstants.SERVICE_ID, UpdaterDirectConstants.EVENT_UPDATE_STATE_CHANGED, 0, payload.toByteArray())
        }

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        require(serviceId == UpdaterDirectConstants.SERVICE_ID)
        val reader = WireCodec.Reader(request)
        val reply = WireCodec.Writer()
        when (methodId) {
            UpdaterDirectConstants.METHOD_CURRENT_STATE -> state.encodeWire(reply)
            UpdaterDirectConstants.METHOD_MARK_HEALTHY -> {
                val slot = state.activeSlot.copy(healthy = true, bootAttempts = 0, pendingSlot = null)
                state = state.copy(phase = UpdatePhase.Idle, activeSlot = slot)
                slot.encodeWire(reply)
            }
            UpdaterDirectConstants.METHOD_CHECK -> {
                val options = UpdateCheckOptions.decodeWire(reader)
                state = state.copy(phase = UpdatePhase.Checking, available = null)
                val update = release.takeIf { options.channel == "stable" && options.includeOta }
                state = state.copy(
                    phase = if (update == null) UpdatePhase.UpToDate else UpdatePhase.Available,
                    available = update,
                )
                reply.putBool(update != null)
                update?.encodeWire(reply)
            }
            UpdaterDirectConstants.METHOD_DOWNLOAD -> {
                val update = checkNotNull(state.available)
                require(WireCodec.decodeRawStr(request) == update.updateId)
                state = state.copy(phase = UpdatePhase.Downloading)
                val progress = UpdateProgress(
                    updateId = update.updateId,
                    phase = state.phase,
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
                state = state.copy(phase = UpdatePhase.Applying)
                state = state.copy(
                    phase = UpdatePhase.RestartRequired,
                    activeSlot = state.activeSlot.copy(pendingSlot = "b"),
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
suspend fun watchUpdateEvents(
    updater: UpdaterClient,
    onProgress: (UpdateProgress) -> Unit,
    onStateChange: (UpdateStateEvent) -> Unit,
    onRollback: (ActiveSlotInfo, String) -> Unit,
) = coroutineScope {
    launch { updater.updateProgress.collect { onProgress(it.progress) } }
    launch { updater.updateStateChanged.collect { onStateChange(it.event) } }
    launch { updater.slotRolledBack.collect { onRollback(it.slot, it.reason) } }
}
// #endregion events

fun main() = runBlocking {
    NvServiceRegistry.setDefaultTransport(DemoUpdaterTransport())
    try {
        UpdaterClient().use { updater ->
            val progress = mutableListOf<UpdateProgress>()
            val states = mutableListOf<UpdateStateEvent>()
            val events = launch(Dispatchers.Unconfined) {
                watchUpdateEvents(updater, progress::add, states::add) { slot, reason ->
                    error("Unexpected rollback to ${slot.slotName} because $reason")
                }
            }
            try {
                runUpdateCycle(updater)
                val state = updater.currentState()
                val expectedProgress = UpdateProgress(
                    updateId = "ota-2", phase = UpdatePhase.Downloading, bytesDownloaded = 4096, totalBytes = 4096,
                )
                check(progress == listOf(expectedProgress)) { "Unexpected progress events $progress" }
                val phases = states.map { it.phase }
                check(phases == listOf(
                    UpdatePhase.Idle, UpdatePhase.Checking, UpdatePhase.Available, UpdatePhase.Downloading,
                    UpdatePhase.ReadyToApply, UpdatePhase.Applying, UpdatePhase.RestartRequired,
                )) { "Unexpected updater phases $phases" }
                check(states.all { it.activeSlot.slotName == "a" && it.activeSlot.healthy && it.activeSlot.bootAttempts == 0 })
                check(states.last() == state && state.activeSlot.pendingSlot == "b")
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
