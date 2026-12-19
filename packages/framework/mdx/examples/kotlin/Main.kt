package io.github.nativeview.mdx.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.Block
import io.github.nativeview.hybrid.CompiledDocument
import io.github.nativeview.hybrid.HighlightLine
import io.github.nativeview.hybrid.HighlightSpan
import io.github.nativeview.hybrid.Inline
import io.github.nativeview.hybrid.KeyValue
import io.github.nativeview.hybrid.MdxClient
import io.github.nativeview.hybrid.MdxDirectConstants
import io.github.nativeview.hybrid.MdxTokenKind
import io.github.nativeview.hybrid.SearchDocInput
import io.github.nativeview.hybrid.SearchHit
import io.github.nativeview.hybrid.TocHeading

private class LocalMdxTransport : NvTransport {
    private var nextId: Long = 1L
    private val indexes = HashMap<Long, String>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            MdxDirectConstants.METHOD_COMPILE_DOCUMENT -> {
                val r = WireCodec.Reader(request)
                val route = r.readStr(); val sourcePath = r.readStr(); r.readStr()
                r.requireEnd()
                CompiledDocument(
                    route = route,
                    sourcePath = sourcePath,
                    title = "Intro",
                    description = "Build native docs.",
                    frontmatter = listOf(KeyValue("title", "Intro")),
                    toc = listOf(TocHeading(1, "welcome", "Welcome", 5)),
                    blocks = listOf(Block.Heading(1, "welcome", listOf(Inline.Text("Welcome")), "Welcome", 5)),
                    plainText = "Welcome Build native docs.",
                ).encodeWire(w)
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
            MdxDirectConstants.METHOD_SEARCH_BUILD -> {
                val r = WireCodec.Reader(request)
                val n = r.readU32()
                var route = "/intro"
                for (i in 0 until n) {
                    val d = SearchDocInput.decodeWire(r)
                    if (i == 0) route = d.route
                }
                r.requireEnd()
                val id = nextId++
                indexes[id] = route
                w.putU64(id)
                w.toByteArray()
            }
            MdxDirectConstants.METHOD_SEARCH_QUERY -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.readStr(); r.readU32()
                r.requireEnd()
                val route = indexes[id]
                    ?: throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                w.putU32(1)
                SearchHit(route, "Intro", "Intro", "", "Build native docs.", 4.0f).encodeWire(w)
                w.toByteArray()
            }
            MdxDirectConstants.METHOD_SEARCH_DESTROY -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (indexes.remove(id) == null) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                }
                ByteArray(0)
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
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

fun main() {
    NvServiceRegistry.setDefaultTransport(LocalMdxTransport())
    // #region quickstart
    MdxClient().use { mdx ->
        val src = "---\ntitle: Intro\n---\n\n# Welcome\n\nBuild **native** docs."
        val doc = mdx.compileDocument("/intro", "intro.mdx", src)
        check(doc.title == "Intro" && doc.blocks.first() is Block.Heading)

        val lines = mdx.highlightCode("rust", "fn main() {}")
        check(lines.size == 1)

        mdx.searchBuild(listOf(SearchDocInput("/intro", "intro.mdx", src))).use { index ->
            val hits = mdx.searchQuery(index, "native", 5)
            check(hits.first().route == "/intro")
            // #endregion quickstart
            println("Kotlin MdxClient example passed: ${doc.title}")
        }
    }
}
