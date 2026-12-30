package io.github.nativeview.fonts.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.*
import kotlinx.coroutines.runBlocking

private class DemoFontsProvider(private val fontPath: String) : FontsProvider {
    private val fonts = mutableMapOf<Int, RegisteredFont>()
    private var nextHandle = 1

    override fun capabilities(surfaceToken: Long) = FontCapabilities(registerFile = true, unregister = true)

    override fun registerFile(
        surfaceToken: Long,
        requestId: Long,
        family: String,
        path: String,
        onDone: (Int, RegisteredFont?) -> Unit,
    ) {
        if (path != fontPath) {
            onDone(ModStatus.NOT_FOUND.code, null)
            return
        }
        val font = RegisteredFont(handle = nextHandle++, family = family, weight = 400, style = FontStyle.Normal)
        fonts[font.handle] = font
        onDone(ModStatus.OK.code, font)
    }

    override fun registerBytes(
        surfaceToken: Long,
        requestId: Long,
        family: String,
        data: ByteArray,
        onDone: (Int, RegisteredFont?) -> Unit,
    ) = onDone(ModStatus.UNSUPPORTED.code, null)

    override fun listRegistered(surfaceToken: Long) = fonts.values.toList()
    override fun listSystemFamilies(surfaceToken: Long) = emptyList<String>()
    override fun unregister(surfaceToken: Long, handle: Int) {
        fonts.remove(handle)
    }
}

suspend fun registerBrandFont(path: String): RegisteredFont {
    // #region register
    val font = FontsClient().registerFile("Brand Sans", path)
    // #endregion register
    return font
}

fun main() = runBlocking {
    val path = "fonts/BrandSans-Regular.ttf"
    NvServiceRegistry.registerProvider(FontsDirectConstants.SERVICE_ID, DemoFontsProvider(path))
    try {
        val font = registerBrandFont(path)
        check(font.family == "Brand Sans" && font.weight == 400 && font.handle > 0)
        val client = FontsClient()
        check(client.listRegistered() == listOf(font))
        client.unregister(font.handle)
        check(client.listRegistered().isEmpty())
        println("Kotlin FontsClient example passed: ${font.family}")
    } finally {
        NvServiceRegistry.clear()
    }
}
