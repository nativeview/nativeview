package io.github.nativeview.clipboard.example

import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ClipboardClient
import io.github.nativeview.hybrid.ClipboardDirectConstants
import io.github.nativeview.hybrid.ClipboardFormat
import io.github.nativeview.hybrid.HybridClipboardHost
import io.github.nativeview.hybrid.RichClipboardPayload
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

/**
 * Minimal in-process [HybridClipboardHost] so this example runs standalone on desktop JVM
 * without Android's `ClipboardManager` (on Android, pass `AndroidClipboardHost(context)`).
 */
private class InMemoryClipboardHost : HybridClipboardHost {
    private var text: String? = null
    private var rich: RichClipboardPayload? = null
    private var png: ByteArray? = null
    private var files: List<String>? = null

    override fun readText(surfaceToken: Long): String? = text
    override fun writeText(surfaceToken: Long, text: String) {
        this.text = text; this.rich = null
    }
    override fun hasText(surfaceToken: Long): Boolean = !text.isNullOrEmpty()
    override fun clear(surfaceToken: Long) {
        text = null; rich = null; png = null; files = null
    }
    override fun readTextAsync(surfaceToken: Long, requestId: Long, onDone: (Int, String?) -> Unit) =
        onDone(0, text)
    override fun writeTextAsync(surfaceToken: Long, requestId: Long, text: String, onDone: (Int) -> Unit) {
        writeText(surfaceToken, text); onDone(0)
    }
    override fun readRich(surfaceToken: Long): RichClipboardPayload? = rich
    override fun writeRich(surfaceToken: Long, payload: RichClipboardPayload) {
        rich = payload; text = payload.plainText
    }
    override fun hasFormat(surfaceToken: Long, format: ClipboardFormat): Boolean = when (format) {
        ClipboardFormat.PlainText -> text != null
        ClipboardFormat.Html -> rich?.html != null
        ClipboardFormat.Rtf -> rich?.rtf != null
        ClipboardFormat.ImagePng -> png != null
        ClipboardFormat.FileList -> files != null
    }
    override fun readRichAsync(surfaceToken: Long, requestId: Long, onDone: (Int, RichClipboardPayload?) -> Unit) =
        onDone(0, rich)
    override fun writeRichAsync(surfaceToken: Long, requestId: Long, payload: RichClipboardPayload, onDone: (Int) -> Unit) {
        writeRich(surfaceToken, payload); onDone(0)
    }
    override fun readImagePng(surfaceToken: Long): ByteArray? = png
    override fun writeImagePng(surfaceToken: Long, png: ByteArray) { this.png = png }
    override fun readImagePngAsync(surfaceToken: Long, requestId: Long, onDone: (Int, ByteArray?) -> Unit) =
        onDone(0, png)
    override fun writeImagePngAsync(surfaceToken: Long, requestId: Long, png: ByteArray, onDone: (Int) -> Unit) {
        this.png = png; onDone(0)
    }
    override fun readFiles(surfaceToken: Long): List<String>? = files
    override fun writeFiles(surfaceToken: Long, paths: List<String>) { this.files = paths }
    override fun readFilesAsync(surfaceToken: Long, requestId: Long, onDone: (Int, List<String>?) -> Unit) =
        onDone(0, files)
    override fun writeFilesAsync(surfaceToken: Long, requestId: Long, paths: List<String>, onDone: (Int) -> Unit) {
        this.files = paths; onDone(0)
    }
}

fun main() {
    // #region quickstart
    // On Android, pass `AndroidClipboardHost(context)` (in-process, zero FFI hop)
    // or `JniNvTransport(runtimeHandle)` to call a service registered in another language.
    val clipboard = ClipboardClient(InMemoryClipboardHost())

    clipboard.writeText("Hello from Kotlin ClipboardClient")
    check(clipboard.hasText())
    check(clipboard.readText() == "Hello from Kotlin ClipboardClient")

    // Result-returning API avoids exceptions when handling expected clipboard errors.
    val rich = RichClipboardPayload(plainText = "Native View", html = "<b>Native View</b>", rtf = null)
    check(clipboard.writeRichResult(rich).isSuccess)
    check(clipboard.hasFormat(ClipboardFormat.Html))
    check(clipboard.readRich() == rich)

    // Suspend API (works with standard Kotlin coroutines and zero external runtime deps).
    var asyncText: String? = null
    suspend {
        clipboard.writeTextAsync("Hello suspend from Kotlin")
        asyncText = clipboard.readTextAsync()
    }.startCoroutine(object : Continuation<Unit> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) { result.getOrThrow() }
    })
    check(asyncText == "Hello suspend from Kotlin")

    clipboard.clear()
    // #endregion quickstart
    println("Kotlin ClipboardClient example passed: $asyncText")
}
