package io.github.nativeview.android

import android.os.Handler
import android.os.Looper
import io.github.nativeview.host.RuntimeSurface
import io.github.nativeview.host.generated.NvRuntimeAbi
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.Duration

/** Robolectric behavioral tests for Android's Choreographer + Handler [io.github.nativeview.host.FrameScheduler]. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class NvAndroidFrameSchedulerTest {
    @Test
    fun routesNextFrameAfterMsAndIdleCancel() {
        val main = Handler(Looper.getMainLooper())
        val scheduler = NvAndroidViewSurface.createAndroidFrameScheduler(main)
        var runs = 0
        val tick = Runnable { runs++ }

        // AFTER_MS fires after its delay when not cancelled.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 50, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(20))
        assertEquals(0, runs)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(40))
        assertEquals(1, runs)

        // IDLE cancels a pending AFTER_MS callback before it fires.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_AFTER_MS, 50, scheduler, tick)
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(100))
        assertEquals(1, runs)

        // NEXT_FRAME posts a Choreographer frame callback and fires on the next frame; IDLE cancels it.
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME, 0, scheduler, tick)
        RuntimeSurface.dispatchTickDemand(NvRuntimeAbi.TICK_DEMAND_IDLE, 0, scheduler, tick)
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(32))
        assertEquals(1, runs)
    }
}
