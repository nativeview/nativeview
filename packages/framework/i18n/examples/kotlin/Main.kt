package io.github.nativeview.i18n.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.I18nClient
import io.github.nativeview.hybrid.I18nDirectConstants
import io.github.nativeview.hybrid.MessageArg
import io.github.nativeview.hybrid.MessageEntry
import io.github.nativeview.hybrid.PluralCategory
import io.github.nativeview.hybrid.PluralKind

private class LocalI18nTransport : NvTransport {
    private var nextId: Long = 1L
    private val translators = HashSet<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            I18nDirectConstants.METHOD_CREATE_TRANSLATOR -> {
                val r = WireCodec.Reader(request)
                r.readStr(); r.readStr(); r.requireEnd()
                val id = nextId++
                translators.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            I18nDirectConstants.METHOD_DESTROY_TRANSLATOR -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.requireEnd()
                if (!translators.remove(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            I18nDirectConstants.METHOD_INSERT_MESSAGES -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.readStr()
                val n = r.readU32()
                repeat(n) { MessageEntry.decodeWire(r) }
                r.requireEnd()
                if (!translators.contains(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            I18nDirectConstants.METHOD_TRANSLATE -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.readStr()
                val n = r.readU32()
                val args = List(n) { MessageArg.decodeWire(r) }
                r.requireEnd()
                if (!translators.contains(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                val user = args.filterIsInstance<MessageArg.Text>().firstOrNull { it.name == "user" }?.value ?: ""
                val count = args.filterIsInstance<MessageArg.Integer>().firstOrNull { it.name == "count" }?.value ?: 0L
                "Hi $user, $count items".toByteArray(Charsets.UTF_8)
            }
            I18nDirectConstants.METHOD_PLURAL_CATEGORY_INT -> {
                val r = WireCodec.Reader(request)
                r.readStr(); r.readU32(); val v = r.readI64(); r.requireEnd()
                w.putU32((if (v == 1L) PluralCategory.One else PluralCategory.Few).rawValue)
                w.toByteArray()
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
    NvServiceRegistry.setDefaultTransport(LocalI18nTransport())
    // #region quickstart
    I18nClient().use { i18n ->
        i18n.createTranslator("en-US", "en-US").use { tr ->
            i18n.insertMessages(
                tr,
                "en-US",
                listOf(
                    MessageEntry(
                        "items",
                        "Hi {user}, {count, plural, =0 {no items} one {# item} other {# items}}",
                    ),
                ),
            )
            val text = i18n.translate(
                tr,
                "items",
                listOf(MessageArg.Text("user", "Ada"), MessageArg.Integer("count", 3L)),
            )
            check(text == "Hi Ada, 3 items")

            val plural = i18n.pluralCategoryInt("pl-PL", PluralKind.Cardinal, 3L)
            check(plural == PluralCategory.Few)
            // #endregion quickstart
            println("Kotlin I18nClient example passed: $text")
        }
    }
}
