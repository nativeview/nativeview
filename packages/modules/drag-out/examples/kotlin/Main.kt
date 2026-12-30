package io.github.nativeview.drag_out.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

private class DemoDragOutProvider : DragOutProvider {
    private var nextSessionId = 1

    override fun capabilities(surfaceToken: Long) =
        DragOutCapabilities(supportsDragOut = true, supportsFiles = true)

    override fun startDrag(
        surfaceToken: Long,
        requestId: Long,
        request: DragOutRequest,
        onDone: (Int, DragOutResult?) -> Unit,
    ) {
        val item = request.items.singleOrNull()
        val allowsCopy = request.allowedOperations and 1 != 0
        val accepted = item?.kind == DragItemKind.File && !item.text.isNullOrBlank() && allowsCopy
        val result = DragOutResult(
            sessionId = nextSessionId++,
            operation = if (accepted) DragOperation.Copy else DragOperation.None,
            accepted = accepted,
        )
        onDone(ModStatus.OK.code, result)
    }

    override fun cancelDrag(surfaceToken: Long) = false
}

fun main() = runBlocking {
    NvServiceRegistry.registerProvider(DragOutDirectConstants.SERVICE_ID, DemoDragOutProvider())
    try {
        // #region start
        val client = DragOutClient()
        val result = client.startDrag(
            DragOutRequest(
                items = listOf(
                    DragOutItem(
                        kind = DragItemKind.File,
                        mimeType = "application/pdf",
                        text = "/tmp/report.pdf",
                        filename = "report.pdf",
                    ),
                ),
                allowedOperations = 7,
                originX = 24f,
                originY = 24f,
            ),
        )
        // #endregion start

        check(result.accepted && !result.cancelled)
        check(result.operation == DragOperation.Copy && result.sessionId > 0)
        println("Kotlin DragOutClient example passed: ${result.operation}")
    } finally {
        NvServiceRegistry.clear()
    }
}
