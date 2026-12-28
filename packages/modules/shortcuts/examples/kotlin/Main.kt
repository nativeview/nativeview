package io.github.nativeview.shortcuts.example

import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.KeyTrigger
import io.github.nativeview.hybrid.PhysicalKeyCode
import io.github.nativeview.hybrid.PlatformKeyStyle
import io.github.nativeview.hybrid.ShortcutControlPolicy
import io.github.nativeview.hybrid.ShortcutInput
import io.github.nativeview.hybrid.ShortcutInputPolicy
import io.github.nativeview.hybrid.ShortcutSpec
import io.github.nativeview.hybrid.ShortcutsClient
import io.github.nativeview.hybrid.ShortcutsDirectConstants

private class LocalShortcutsTransport : NvTransport {
    private var nextScope = 0
    private var nextBinding = 0
    private val bindings = mutableListOf<Pair<Int, ShortcutSpec>>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        val w = WireCodec.Writer()
        return when (methodId) {
            ShortcutsDirectConstants.METHOD_PUSH_SCOPE -> {
                val r = WireCodec.Reader(request)
                r.readI32(); r.readBool(); r.readBool(); r.requireEnd()
                w.putU32(++nextScope)
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_REGISTER -> {
                val r = WireCodec.Reader(request)
                r.readU32()
                val spec = ShortcutSpec.decodeWire(r)
                r.requireEnd()
                val id = ++nextBinding
                bindings.add(id to spec)
                w.putU32(id)
                w.toByteArray()
            }
            ShortcutsDirectConstants.METHOD_FORMAT_HINT -> {
                val r = WireCodec.Reader(request)
                ShortcutSpec.decodeWire(r)
                val platform = PlatformKeyStyle.fromRaw(r.readU32())
                r.requireEnd()
                (if (platform == PlatformKeyStyle.Apple) "\u2318K" else "Ctrl+K").toByteArray(Charsets.UTF_8)
            }
            ShortcutsDirectConstants.METHOD_RESOLVE -> {
                val r = WireCodec.Reader(request)
                val inp = ShortcutInput.decodeWire(r)
                r.readU32(); r.requireEnd()
                val hit = bindings.firstOrNull { (_, s) ->
                    s.trigger == KeyTrigger.Physical(PhysicalKeyCode.KeyK) && inp.code == "KeyK" && inp.meta
                }?.first
                if (hit == null) w.putBool(false) else { w.putBool(true); w.putU32(hit) }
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
    NvServiceRegistry.setDefaultTransport(LocalShortcutsTransport())
    // #region quickstart
    ShortcutsClient().use { shortcuts ->
        val scope = shortcuts.pushScope(0, active = true, blocksLowerScopes = false)
        val cmdK = ShortcutSpec(
            mods = 1, // PRIMARY
            trigger = KeyTrigger.Physical(PhysicalKeyCode.KeyK),
            inputPolicy = ShortcutInputPolicy.AllowInTextInput,
            controlPolicy = ShortcutControlPolicy.BlockOnInteractiveControl,
            preventDefault = true,
            allowRepeat = false,
        )
        val bindingId = shortcuts.register(scope, cmdK)

        val hint = shortcuts.formatHint(cmdK, PlatformKeyStyle.Apple)
        check(hint == "\u2318K")

        val input = ShortcutInput(
            key = "k",
            code = "KeyK",
            ctrl = false,
            meta = true,
            shift = false,
            alt = false,
            repeat = false,
            inTextInput = true,
            inInteractiveControl = false,
            isComposing = false,
            keyCode = 0,
        )
        val matched = shortcuts.resolve(input, PlatformKeyStyle.Apple)
        check(matched == bindingId)
        // #endregion quickstart
        println("Kotlin ShortcutsClient example passed: $hint")
    }
}
