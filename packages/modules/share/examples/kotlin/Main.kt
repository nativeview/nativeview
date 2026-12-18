package io.github.nativeview.share.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.ShareClient
import io.github.nativeview.hybrid.ShareDirectConstants
import io.github.nativeview.hybrid.ShareOutcome
import io.github.nativeview.hybrid.SharePayload
import io.github.nativeview.hybrid.ShareProvider
import io.github.nativeview.hybrid.ShareResult
import kotlinx.coroutines.runBlocking

private class InMemoryShareProvider : ShareProvider {
    override fun canShare(surfaceToken: Long): Boolean = true
    override fun share(
        surfaceToken: Long,
        requestId: Long,
        payload: SharePayload,
        onDone: (Int, ShareResult?) -> Unit,
    ) {
        onDone(0, ShareResult(outcome = ShareOutcome.Completed, activityType = "example.share"))
    }
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(ShareDirectConstants.SERVICE_ID, InMemoryShareProvider())

    // #region quickstart
    val share = ShareClient()

    val available = share.canShare()
    val result = share.share(
        SharePayload(
            title = "NativeView Docs",
            text = "Cross-platform native UI",
            url = "https://nativeview.dev/docs",
            filePaths = emptyList(),
            subject = "NativeView",
        ),
    )
    // #endregion quickstart

    check(available)
    check(result.outcome == ShareOutcome.Completed)
    println("Kotlin ShareClient example passed: ${result.activityType}")
}
