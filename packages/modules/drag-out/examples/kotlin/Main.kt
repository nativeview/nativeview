package io.github.nativeview.drag_out.example

import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

fun main() = runBlocking {
    // #region start
    val client = DragOutClient()
    val result = client.startDrag(
        DragOutRequest(
            items = listOf(
                DragOutItem(kind = DragItemKind.File, mimeType = "application/pdf", text = "/tmp/report.pdf", filename = "report.pdf"),
            ),
            allowedOperations = 7,
            originX = 24f,
            originY = 24f,
        ),
    )
    result.accepted
    // #endregion start
}
