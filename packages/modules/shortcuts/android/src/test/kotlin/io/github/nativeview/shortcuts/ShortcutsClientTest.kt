package io.github.nativeview.shortcuts

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.KeyTrigger
import io.github.nativeview.hybrid.NamedShortcutKey
import io.github.nativeview.hybrid.PhysicalKeyCode
import io.github.nativeview.hybrid.PlatformKeyStyle
import io.github.nativeview.hybrid.ShortcutControlPolicy
import io.github.nativeview.hybrid.ShortcutInput
import io.github.nativeview.hybrid.ShortcutInputPolicy
import io.github.nativeview.hybrid.ShortcutSpec
import io.github.nativeview.hybrid.ShortcutsClient
import io.github.nativeview.hybrid.ShortcutsDirectConstants
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("mac") -> "lib$stem.dylib"
        os.contains("win") -> "$stem.dll"
        else -> "lib$stem.so"
    }
}

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun makeInput(
    key: String,
    code: String = "",
    ctrl: Boolean = false,
    meta: Boolean = false,
    shift: Boolean = false,
    alt: Boolean = false,
    inTextInput: Boolean = false,
    inInteractiveControl: Boolean = false,
) = ShortcutInput(
    key = key,
    code = code,
    ctrl = ctrl,
    meta = meta,
    shift = shift,
    alt = alt,
    repeat = false,
    inTextInput = inTextInput,
    inInteractiveControl = inInteractiveControl,
    isComposing = false,
    keyCode = 0,
)

private class LocalShortcutsWireTransport : NvTransport {
    private var nextScope = 1
    private var nextBinding = 1
    private val bindings = mutableMapOf<Int, ShortcutSpec>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            ShortcutsDirectConstants.METHOD_PUSH_SCOPE -> {
                val r = WireCodec.Reader(request)
                r.readI32(); r.readBool(); r.readBool()
                r.requireEnd()
                w.putU32(nextScope++)
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_REGISTER -> {
                val r = WireCodec.Reader(request)
                r.readU32()
                val spec = ShortcutSpec.decodeWire(r)
                r.requireEnd()
                val id = nextBinding++
                bindings[id] = spec
                w.putU32(id)
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_FORMAT_HINT -> {
                val r = WireCodec.Reader(request)
                val spec = ShortcutSpec.decodeWire(r)
                val platform = PlatformKeyStyle.fromRaw(r.readU32())
                r.requireEnd()
                val prefix = if (platform == PlatformKeyStyle.Apple) "\u2318" else "Ctrl+"
                val key = when (val t = spec.trigger) {
                    is KeyTrigger.Physical -> if (t.value == PhysicalKeyCode.KeyK) "K" else t.value.name
                    is KeyTrigger.LogicalChar -> String(Character.toChars(t.value))
                    is KeyTrigger.Named -> t.value.name
                }
                (prefix + key).toByteArray(Charsets.UTF_8)
            }
            ShortcutsDirectConstants.METHOD_RESOLVE -> {
                val r = WireCodec.Reader(request)
                val inp = ShortcutInput.decodeWire(r)
                PlatformKeyStyle.fromRaw(r.readU32())
                r.requireEnd()
                val match = bindings.entries.firstOrNull { (_, s) ->
                    when (val t = s.trigger) {
                        is KeyTrigger.Physical -> t.value == PhysicalKeyCode.KeyK && inp.code == "KeyK" && inp.meta
                        is KeyTrigger.LogicalChar -> inp.key == String(Character.toChars(t.value))
                        is KeyTrigger.Named -> inp.key == t.value.name
                    }
                }?.key
                if (match == null) w.putBool(false) else { w.putBool(true); w.putU32(match) }
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_PARSE_PHYSICAL_CODE -> {
                val code = String(request, Charsets.UTF_8)
                val parsed = if (code == "KeyK") PhysicalKeyCode.KeyK else null
                if (parsed == null) w.putBool(false) else { w.putBool(true); w.putU32(parsed.rawValue) }
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_CLEAR -> {
                bindings.clear()
                ByteArray(0)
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

class ShortcutsClientTest {
    @Test
    fun shortcutsClientWireCodecAndTaggedKeyTriggerRoundTrip() {
        ShortcutsClient(LocalShortcutsWireTransport()).use { client ->
            val scope = client.pushScope(0, active = true, blocksLowerScopes = false)
            val cmdK = ShortcutSpec(
                mods = 1,
                trigger = KeyTrigger.Physical(PhysicalKeyCode.KeyK),
                inputPolicy = ShortcutInputPolicy.AllowInTextInput,
                controlPolicy = ShortcutControlPolicy.BlockOnInteractiveControl,
                preventDefault = true,
                allowRepeat = false,
            )
            val id = client.register(scope, cmdK)
            assertEquals("\u2318K", client.formatHint(cmdK, PlatformKeyStyle.Apple))
            assertEquals("Ctrl+K", client.formatHint(cmdK, PlatformKeyStyle.Standard))
            assertEquals(id, client.resolve(makeInput(key = "k", code = "KeyK", meta = true), PlatformKeyStyle.Apple))
            assertEquals(PhysicalKeyCode.KeyK, client.parsePhysicalCode("KeyK"))
            assertNull(client.parsePhysicalCode("UnknownKey"))
            client.clear()
        }
    }

    @Test
    fun shortcutsClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_SHORTCUTS_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_shortcuts")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build shortcuts` to run live JniNvTransport test",
        )

        ShortcutsModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                ShortcutsClient(tx).use { client ->
                    client.clear()
                    val global = client.pushScope(0, active = true, blocksLowerScopes = false)
                    val cmdK = ShortcutSpec(
                        mods = 1,
                        trigger = KeyTrigger.Physical(PhysicalKeyCode.KeyK),
                        inputPolicy = ShortcutInputPolicy.AllowInTextInput,
                        controlPolicy = ShortcutControlPolicy.BlockOnInteractiveControl,
                        preventDefault = true,
                        allowRepeat = false,
                    )
                    val id = client.register(global, cmdK)
                    assertEquals("\u2318K", client.formatHint(cmdK, PlatformKeyStyle.Apple))
                    assertEquals(
                        id,
                        client.resolve(
                            makeInput(key = "k", code = "KeyK", meta = true, inTextInput = true),
                            PlatformKeyStyle.Apple,
                        ),
                    )
                    val modal = client.pushScope(10, active = true, blocksLowerScopes = true)
                    val escId = client.register(
                        modal,
                        ShortcutSpec(
                            mods = 0,
                            trigger = KeyTrigger.Named(NamedShortcutKey.Escape),
                            inputPolicy = ShortcutInputPolicy.AllowInTextInput,
                            controlPolicy = ShortcutControlPolicy.BlockOnInteractiveControl,
                            preventDefault = true,
                            allowRepeat = false,
                        ),
                    )
                    assertNull(client.resolve(makeInput(key = "k", code = "KeyK", meta = true), PlatformKeyStyle.Apple))
                    assertEquals(escId, client.resolve(makeInput(key = "Escape"), PlatformKeyStyle.Apple))
                    assertNotNull(client.parseNamedKey("Esc"))
                    assertThrows(Exception::class.java) { client.register(99999, cmdK) }
                    client.clear()
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
