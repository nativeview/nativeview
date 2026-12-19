package io.github.nativeview.gestures

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.Composition
import io.github.nativeview.hybrid.FrameDemand
import io.github.nativeview.hybrid.GestureOutcome
import io.github.nativeview.hybrid.GesturePhase
import io.github.nativeview.hybrid.GestureSpecNode
import io.github.nativeview.hybrid.GestureStepResult
import io.github.nativeview.hybrid.GesturesClient
import io.github.nativeview.hybrid.GesturesDirectConstants
import io.github.nativeview.hybrid.LongPressConfig
import io.github.nativeview.hybrid.PointerFilter
import io.github.nativeview.hybrid.PointerInput
import io.github.nativeview.hybrid.PointerKind
import io.github.nativeview.hybrid.PointerPhase
import io.github.nativeview.hybrid.TapConfig
import io.github.nativeview.hybrid.TreePriority
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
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

private val defaultFilter = PointerFilter(7, 1, 1, 10)

private class LocalGesturesWireTransport : NvTransport {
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
            GesturesDirectConstants.METHOD_LIVE_ARENA_COUNT -> {
                w.putU32(arenas.size)
                w.toByteArray()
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
                            target = sample.hitTarget!!,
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

class GesturesClientTest {
    @Test
    fun gesturesClientWireRoundTripExercisesHandlesAndTaggedUnions() {
        GesturesClient(LocalGesturesWireTransport()).use { client ->
            client.createArena(800f, 600f).use { arena ->
                assertEquals(1, client.liveArenaCount())
                val spec = GestureSpecNode.Tap(TapConfig(1, 0, 0, 0f, 0f, defaultFilter), 0, emptyList())
                val target = client.addTarget(arena, null, TreePriority.Default, spec)
                client.onPointer(
                    arena,
                    PointerInput(PointerKind.Touch, 1, PointerPhase.Down, 0, 1, 120f, 120f, true, 0, 10_000L, target, false),
                )
                val up = client.onPointer(
                    arena,
                    PointerInput(PointerKind.Touch, 1, PointerPhase.Up, 0, 0, 120f, 120f, true, 0, 40_000L, target, false),
                )
                assertEquals(1, up.outcomes.size)
                val tap = up.outcomes[0] as GestureOutcome.Tap
                assertEquals(target, tap.target)
                assertEquals(GesturePhase.End, tap.phase)
                assertEquals(FrameDemand.Idle, up.nextDemand)
            }
            assertEquals(0, client.liveArenaCount())
        }
    }

    @Test
    fun gesturesClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_GESTURES_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_gestures")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build gestures` to run live JniNvTransport test",
        )

        GesturesModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 800f, 600f, 2f)
        assertTrue(handle != 0L)

        try {
            JniNvTransport(handle).use { tx ->
                GesturesClient(tx).use { client ->
                    client.createArena(800f, 600f).use { arena ->
                        assertEquals(1, client.liveArenaCount())
                        assertTrue(client.isIdle(arena))

                        val group = GestureSpecNode.Group(
                            Composition.Exclusive,
                            listOf(
                                GestureSpecNode.Tap(TapConfig(2, 0, 250, 0f, 0f, defaultFilter), 10, emptyList()),
                                GestureSpecNode.Tap(TapConfig(1, 0, 0, 0f, 0f, defaultFilter), 11, emptyList()),
                            ),
                            0,
                            emptyList(),
                        )
                        val target = client.addTarget(arena, null, TreePriority.Default, group)
                        var sawDoubleTap = false
                        for ((phase, ts) in listOf(
                            PointerPhase.Down to 10_000L,
                            PointerPhase.Up to 40_000L,
                            PointerPhase.Down to 100_000L,
                            PointerPhase.Up to 130_000L,
                        )) {
                            val step = client.onPointer(
                                arena,
                                PointerInput(
                                    PointerKind.Touch, 1, phase, 0, if (phase == PointerPhase.Down) 1 else 0,
                                    120f, 120f, true, 0, ts, target, false,
                                ),
                            )
                            if (step.outcomes.any { it is GestureOutcome.Tap && it.tapCount == 2 && it.phase == GesturePhase.End }) {
                                sawDoubleTap = true
                            }
                        }
                        assertTrue(sawDoubleTap)

                        val lpTarget = client.addTarget(
                            arena,
                            null,
                            TreePriority.Default,
                            GestureSpecNode.LongPress(LongPressConfig(400, 10f, defaultFilter), 20, emptyList()),
                        )
                        val down = client.onPointer(
                            arena,
                            PointerInput(PointerKind.Touch, 2, PointerPhase.Down, 0, 1, 200f, 200f, true, 0, 1_000_000L, lpTarget, false),
                        )
                        assertFalse(down.nextDemand is FrameDemand.Idle)
                        client.tick(arena, 1000L)
                        val fired = client.tick(arena, 1450L)
                        assertTrue(fired.outcomes.any { it is GestureOutcome.LongPress && it.phase == GesturePhase.Active })
                    }
                    assertEquals(0, client.liveArenaCount())
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}
