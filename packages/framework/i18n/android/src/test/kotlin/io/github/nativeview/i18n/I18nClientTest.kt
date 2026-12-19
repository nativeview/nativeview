package io.github.nativeview.i18n

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.CalendarDate
import io.github.nativeview.hybrid.CalendarTime
import io.github.nativeview.hybrid.DateStyle
import io.github.nativeview.hybrid.I18nClient
import io.github.nativeview.hybrid.I18nDirectConstants
import io.github.nativeview.hybrid.IconMirrorPolicy
import io.github.nativeview.hybrid.LocaleDirection
import io.github.nativeview.hybrid.LocaleInfo
import io.github.nativeview.hybrid.MessageArg
import io.github.nativeview.hybrid.MessageEntry
import io.github.nativeview.hybrid.NumberFormatOptions
import io.github.nativeview.hybrid.NumberStyle
import io.github.nativeview.hybrid.PluralCategory
import io.github.nativeview.hybrid.PluralKind
import io.github.nativeview.hybrid.RelativeUnit
import io.github.nativeview.hybrid.RoundingMode
import io.github.nativeview.hybrid.TimeStyle
import io.github.nativeview.hybrid.Weekday
import org.junit.jupiter.api.Assertions.assertEquals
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

private class LocalI18nWireTransport : NvTransport {
    private var nextId: Long = 1L
    private val translators = HashMap<Long, MutableMap<String, String>>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != I18nDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            I18nDirectConstants.METHOD_PARSE_LOCALE -> {
                val tag = String(request, Charsets.UTF_8)
                if (tag.isEmpty()) throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "empty")
                LocaleInfo("ar-EG", "ar", null, "EG", LocaleDirection.Rtl, true).encodeWire(w)
                w.toByteArray()
            }
            I18nDirectConstants.METHOD_CREATE_TRANSLATOR -> {
                val r = WireCodec.Reader(request)
                r.readStr(); r.readStr(); r.requireEnd()
                val id = nextId++
                translators[id] = HashMap()
                w.putU64(id)
                w.toByteArray()
            }
            I18nDirectConstants.METHOD_DESTROY_TRANSLATOR -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.requireEnd()
                if (translators.remove(id) == null) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            I18nDirectConstants.METHOD_LIVE_TRANSLATOR_COUNT -> {
                w.putU32(translators.size)
                w.toByteArray()
            }
            I18nDirectConstants.METHOD_INSERT_MESSAGES -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.readStr()
                val n = r.readU32()
                val map = translators[id]
                    ?: throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                repeat(n) {
                    val e = MessageEntry.decodeWire(r)
                    map[e.key] = e.template
                }
                r.requireEnd()
                ByteArray(0)
            }
            I18nDirectConstants.METHOD_TRANSLATE -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); val key = r.readStr()
                val n = r.readU32()
                val args = List(n) { MessageArg.decodeWire(r) }
                r.requireEnd()
                if (!translators.containsKey(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                val user = args.filterIsInstance<MessageArg.Text>().firstOrNull { it.name == "user" }?.value ?: ""
                val count = args.filterIsInstance<MessageArg.Integer>().firstOrNull { it.name == "count" }?.value ?: 0L
                val out = if (key == "items") "Hi $user, $count items" else key
                out.toByteArray(Charsets.UTF_8)
            }
            I18nDirectConstants.METHOD_PLURAL_CATEGORY_INT -> {
                val r = WireCodec.Reader(request)
                r.readStr(); r.readU32(); val v = r.readI64(); r.requireEnd()
                val cat = if (v == 1L) PluralCategory.One else PluralCategory.Few
                w.putU32(cat.rawValue)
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

class I18nClientTest {
    @Test
    fun i18nClientTaggedMessageArgAndHandleRoundTrip() {
        I18nClient(LocalI18nWireTransport()).use { client ->
            val info = client.parseLocale("ar_EG")
            assertEquals("ar-EG", info.canonicalTag)
            assertTrue(info.isRtl)

            client.createTranslator("en-US", "en-US").use { tr ->
                assertEquals(1, client.liveTranslatorCount())
                client.insertMessages(tr, "en-US", listOf(MessageEntry("items", "Hi {user}, {count} items")))
                val out = client.translate(
                    tr,
                    "items",
                    listOf(
                        MessageArg.Text("user", "Ada"),
                        MessageArg.Integer("count", 3L),
                        MessageArg.FixedDecimal("ratio", 1.5, 2),
                    ),
                )
                assertEquals("Hi Ada, 3 items", out)
            }
            assertEquals(0, client.liveTranslatorCount())
            assertEquals(PluralCategory.Few, client.pluralCategoryInt("pl-PL", PluralKind.Cardinal, 3L))
        }
    }

    @Test
    fun i18nClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_I18N_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_i18n")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build i18n` to run live JniNvTransport test",
        )

        I18nModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L)

        try {
            JniNvTransport(handle).use { tx ->
                I18nClient(tx).use { client ->
                    assertEquals("ar-EG", client.parseLocale("ar_EG").canonicalTag)
                    assertTrue(client.shouldMirrorIcon(LocaleDirection.Rtl, IconMirrorPolicy.Directional))

                    client.createTranslator("en-US", "en-US").use { tr ->
                        client.insertMessages(
                            tr,
                            "en-US",
                            listOf(MessageEntry("items", "Hi {user}, {count, plural, one {# item} other {# items}}")),
                        )
                        val rendered = client.translate(
                            tr,
                            "items",
                            listOf(MessageArg.Text("user", "Ada"), MessageArg.Integer("count", 3L)),
                        )
                        assertEquals("Hi Ada, 3 items", rendered)
                    }

                    val opts = NumberFormatOptions(NumberStyle.Decimal, RoundingMode.HalfAwayFromZero, 2, 2, true)
                    assertEquals("1,234.50", client.formatNumber("en-US", 1234.5, opts))
                    assertTrue(client.formatCurrency("en-US", 12.5, "USD").contains("12.50"))
                    assertTrue(client.formatDate("en-US", CalendarDate(2026, 3, 15), DateStyle.Short).isNotEmpty())
                    assertTrue(client.formatTime("de-DE", CalendarTime(14, 30, 5), TimeStyle.Short).contains("14:30"))
                    assertTrue(client.formatRelativeTime("en-US", -2L, RelativeUnit.Hour).contains("2"))
                    assertEquals(PluralCategory.Few, client.pluralCategoryInt("pl-PL", PluralKind.Cardinal, 3L))
                    assertEquals(Weekday.Monday, client.firstDayOfWeek("de-DE"))
                    assertThrows(Exception::class.java) { client.parseLocale("") }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
