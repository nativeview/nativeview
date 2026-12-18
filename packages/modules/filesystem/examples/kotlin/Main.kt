package io.github.nativeview.filesystem.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemClient
import io.github.nativeview.hybrid.FilesystemDirectConstants
import io.github.nativeview.hybrid.FilesystemProvider
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind

private class DemoFilesystemProvider : FilesystemProvider {
    override fun standardPath(surfaceToken: Long, kind: StandardPathKind): String =
        "/mem/${kind.name.lowercase()}"

    override fun pickFiles(
        surfaceToken: Long,
        requestId: Long,
        opts: FilePickerOptions,
        onDone: (Int, List<String>?) -> Unit,
    ) = onDone(0, listOf("/mem/documents/notes.txt"))

    override fun saveFile(
        surfaceToken: Long,
        requestId: Long,
        opts: SaveFileOptions,
        onDone: (Int, String?) -> Unit,
    ) = onDone(0, "/mem/documents/${opts.defaultName ?: "export.txt"}")
}

private fun runQuickstart(): String {
    // #region quickstart
    val fs = FilesystemClient()
    val docs = fs.standardPath(StandardPathKind.Documents)
    // #endregion quickstart
    return docs
}

fun main() {
    NvServiceRegistry.registerProvider(FilesystemDirectConstants.SERVICE_ID, DemoFilesystemProvider())
    try {
        val docs = runQuickstart()
        check(docs == "/mem/documents") { "unexpected path: $docs" }
        println("Kotlin FilesystemClient example passed: $docs")
    } finally {
        NvServiceRegistry.clear()
    }
}
