package io.github.nativeview.examples.gestures

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.FrameDemand
import io.github.nativeview.hybrid.GestureOutcome
import io.github.nativeview.hybrid.GesturePhase
import io.github.nativeview.hybrid.GestureSpecNode
import io.github.nativeview.hybrid.GestureStepResult
import io.github.nativeview.hybrid.GesturesClient
import io.github.nativeview.hybrid.GesturesDirectConstants
import io.github.nativeview.hybrid.PointerFilter
import io.github.nativeview.hybrid.PointerInput
import io.github.nativeview.hybrid.PointerKind
import io.github.nativeview.hybrid.PointerPhase
import io.github.nativeview.hybrid.TapConfig
import io.github.nativeview.hybrid.TreePriority

private class LocalGesturesTransport : NvTransport {
    private var nextArena = 1L
    private var nextTarget = 1
    private val arenas = HashSet<Long>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != GesturesDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            GesturesDirectConstants.METHOD_CREATE_ARENA -> {
                val r = WireCodec.Reader(request)
                r.readF32(); r.readF32(); r.requireEnd()
                val id = nextArena++
                arenas.add(id)
                w.putU64(id)
                w.toByteArray()
            }
            GesturesDirectConstants.METHOD_DESTROY_ARENA -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64(); r.requireEnd()
                if (!arenas.remove(id)) throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                ByteArray(0)
            }
            GesturesDirectConstants.METHOD_ADD_TARGET -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                if (r.readBool()) r.readU32()
                r.readU32()
                GestureSpecNode.decodeWire(r)
                r.requireEnd()
                if (!arenas.contains(id)) throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                w.putU32(nextTarget++)
                w.toByteArray()
            }
            GesturesDirectConstants.METHOD_ON_POINTER -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                val sample = PointerInput.decodeWire(r)
                r.requireEnd()
                if (!arenas.contains(id)) throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                val outcomes = if (sample.phase == PointerPhase.Up && sample.hitTarget != null) {
                    listOf(
                        GestureOutcome.Tap(
                            target = sample.hitTarget,
                            slot = 0,
                            phase = GesturePhase.End,
                            x = sample.x,
                            y = sample.y,
                            pointerCount = 1,
                            timestampUs = sample.timestampUs,
                            tapCount = 1,
                            pointerKind = sample.pointerKind,
                            button = sample.button,
                        ),
                    )
                } else {
                    emptyList()
                }
                GestureStepResult(outcomes, FrameDemand.Idle, false, false, emptyList()).encodeWire(w)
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
    NvServiceRegistry.setDefaultTransport(LocalGesturesTransport())

    // #region quickstart
    GesturesClient().use { gestures ->
        gestures.createArena(800f, 600f).use { arena ->
            val filter = PointerFilter(7, 1, 1, 10)
            val tap = GestureSpecNode.Tap(TapConfig(1, 0, 0, 0f, 0f, filter), 0, emptyList())
            val target = gestures.addTarget(arena, null, TreePriority.Default, tap)

            gestures.onPointer(
                arena,
                PointerInput(PointerKind.Touch, 1, PointerPhase.Down, 0, 1, 120f, 120f, true, 0, 10_000L, target, false),
            )
            val up = gestures.onPointer(
                arena,
                PointerInput(PointerKind.Touch, 1, PointerPhase.Up, 0, 0, 120f, 120f, true, 0, 40_000L, target, false),
            )

            val outcome = up.outcomes.single() as GestureOutcome.Tap
            check(outcome.phase == GesturePhase.End && outcome.tapCount == 1)
            // #endregion quickstart
            println("Kotlin GesturesClient example passed (target=${outcome.target})")
        }
    }
}
