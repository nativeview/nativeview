package io.github.nativeview.updater.example

import io.github.nativeview.hybrid.ApplyMode
import io.github.nativeview.hybrid.UpdateCheckOptions
import io.github.nativeview.hybrid.UpdaterClient
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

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
