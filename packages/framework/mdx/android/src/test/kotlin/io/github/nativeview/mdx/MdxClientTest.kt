package io.github.nativeview.mdx

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.Block
import io.github.nativeview.hybrid.CalloutKind
import io.github.nativeview.hybrid.CompiledDocument
import io.github.nativeview.hybrid.DirectiveBlock
import io.github.nativeview.hybrid.HighlightLine
import io.github.nativeview.hybrid.HighlightSpan
import io.github.nativeview.hybrid.Inline
import io.github.nativeview.hybrid.KeyValue
import io.github.nativeview.hybrid.MdxClient
import io.github.nativeview.hybrid.MdxDirectConstants
import io.github.nativeview.hybrid.MdxTokenKind
import io.github.nativeview.hybrid.PropValue
import io.github.nativeview.hybrid.SearchDocInput
import io.github.nativeview.hybrid.SearchHit
import io.github.nativeview.hybrid.StreamOptions
import io.github.nativeview.hybrid.TocHeading
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private class LocalMdxWireTransport : NvTransport {
    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != MdxDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            MdxDirectConstants.METHOD_COMPILE_DOCUMENT -> {
                val r = WireCodec.Reader(request)
                val route = r.readStr()
                val sourcePath = r.readStr()
                r.readStr()
                r.requireEnd()
                val doc = CompiledDocument(
                    route = route,
                    sourcePath = sourcePath,
                    title = "Guide",
                    description = "Sample",
                    frontmatter = listOf(KeyValue("title", "Guide")),
                    toc = listOf(TocHeading(1, "hello-world", "Hello World", 1)),
                    blocks = listOf(
                        Block.Heading(
                            level = 1,
                            id = "hello-world",
                            content = listOf(Inline.Text("Hello "), Inline.Strong(listOf(Inline.Text("World")))),
                            text = "Hello World",
                            line = 1,
                        ),
                        Block.Directive(
                            DirectiveBlock.Callout(
                                kind = CalloutKind.Tip,
                                title = "Note",
                                blocks = listOf(Block.Paragraph(listOf(Inline.Text("Nested")), 4)),
                                line = 3,
                            ),
                        ),
                    ),
                    plainText = "Hello World",
                )
                doc.encodeWire(w)
                w.toByteArray()
            }
            MdxDirectConstants.METHOD_HIGHLIGHT_CODE -> {
                val r = WireCodec.Reader(request)
                r.readStr(); val code = r.readStr()
                r.requireEnd()
                w.putU32(1)
                HighlightLine(1, false, listOf(HighlightSpan(MdxTokenKind.Keyword, code))).encodeWire(w)
                w.toByteArray()
            }
            MdxDirectConstants.METHOD_IS_SAFE_URL -> {
                val url = String(request, Charsets.UTF_8)
                w.putBool(!url.startsWith("javascript:"))
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class MdxClientTest {
    @Test
    fun mdxClientRecursiveSealedAstWireRoundTrip() {
        MdxClient(LocalMdxWireTransport()).use { client ->
            val doc = client.compileDocument("/guide", "guide.mdx", "# Hello **World**")
            assertEquals("Guide", doc.title)
            val heading = doc.blocks[0] as Block.Heading
            assertEquals(1, heading.level)
            assertTrue(heading.content[1] is Inline.Strong)
            val dir = doc.blocks[1] as Block.Directive
            assertTrue(dir.value is DirectiveBlock.Callout)
            assertTrue(client.isSafeUrl("https://nativeview.org"))
            assertFalse(client.isSafeUrl("javascript:alert(1)"))
            assertEquals(1, client.highlightCode("rust", "fn").size)
        }
    }

    @Test
    fun mdxClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_MDX_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_mdx")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build mdx` to run live JniNvTransport test",
        )

        MdxModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L)

        try {
            JniNvTransport(handle).use { tx ->
                MdxClient(tx).use { client ->
                    val src = "---\ntitle: Guide\n---\n\n# Hello **World**\n\n<Badge count={3} />\n"
                    val doc = client.compileDocument("/guide", "guide.mdx", src)
                    assertEquals("Guide", doc.title)
                    assertTrue(doc.blocks.first() is Block.Heading)
                    val comp = doc.blocks.filterIsInstance<Block.Component>().first()
                    assertEquals("Badge", comp.value.name)
                    assertEquals(PropValue.Integer(3L), comp.value.props.first { it.name == "count" }.value)

                    client.streamCreate(StreamOptions(true, true)).use { stream ->
                        val upd = client.streamPushChunk(stream, "# Stream\n\nBody")
                        assertFalse(upd.finished)
                        assertTrue(client.streamFinish(stream).finished)
                    }
                    assertEquals(0, client.liveStreamCount())

                    client.searchBuild(listOf(SearchDocInput("/r", "r.mdx", "# Routing\n\nStack navigation."))).use { idx ->
                        val bytes = client.searchEncode(idx)
                        client.searchDecode(bytes).use { dec ->
                            val hits: List<SearchHit> = client.searchQuery(dec, "navigation", 5)
                            assertEquals(1, hits.size)
                            assertEquals("/r", hits[0].route)
                        }
                    }
                    assertEquals(0, client.liveSearchCount())
                    assertThrows(Exception::class.java) { client.searchDecode(byteArrayOf(1, 2, 3)) }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
