package io.github.nativeview.filesystem.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.hybrid.AccessMode
import io.github.nativeview.hybrid.FilePickerOptions
import io.github.nativeview.hybrid.FilesystemCapabilities
import io.github.nativeview.hybrid.FilesystemClient
import io.github.nativeview.hybrid.FilesystemDirectConstants
import io.github.nativeview.hybrid.FilesystemProvider
import io.github.nativeview.hybrid.GrantState
import io.github.nativeview.hybrid.SaveFileOptions
import io.github.nativeview.hybrid.StandardPathKind

private class DemoFilesystemProvider : FilesystemProvider {
    override fun capabilities(surfaceToken: Long): FilesystemCapabilities =
        FilesystemCapabilities(
            supportsAppStorage = true,
            supportsUserDirs = true,
            supportsPickFiles = true,
            supportsPickDirectories = true,
            supportsSaveInPlace = true,
            supportsFileIo = true,
            supportsPersistableGrants = true,
            supportsRawPaths = true,
        )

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

    override fun readFile(surfaceToken: Long, requestId: Long, uri: String, onDone: (Int, ByteArray?) -> Unit) =
        onDone(0, byteArrayOf())

    override fun writeFile(surfaceToken: Long, requestId: Long, uri: String, data: ByteArray, onDone: (Int) -> Unit) =
        onDone(0)

    override fun deleteFile(surfaceToken: Long, requestId: Long, uri: String, onDone: (Int) -> Unit) =
        onDone(0)

    override fun persistGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, String?) -> Unit,
    ) = onDone(0, uri)

    override fun resolveGrant(surfaceToken: Long, requestId: Long, token: String, onDone: (Int, String?) -> Unit) =
        onDone(0, token)

    override fun checkGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, GrantState?) -> Unit,
    ) = onDone(0, GrantState.Granted)

    override fun requestGrant(
        surfaceToken: Long,
        requestId: Long,
        uri: String,
        mode: AccessMode,
        onDone: (Int, GrantState?) -> Unit,
    ) = onDone(0, GrantState.Granted)

    override fun releaseGrant(surfaceToken: Long, requestId: Long, token: String, onDone: (Int) -> Unit) =
        onDone(0)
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
