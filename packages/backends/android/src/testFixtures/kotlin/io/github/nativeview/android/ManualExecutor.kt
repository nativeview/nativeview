package io.github.nativeview.android

import android.os.Looper
import java.util.concurrent.Executor
import org.robolectric.Shadows.shadowOf

/**
 * Decode executor for deterministic tests: queued decodes run on the test (main) thread only
 * inside [settle], so a purge or a full queue lands at a fixed point and no assertion depends on
 * thread timing or a deadline. Running on the main thread also keeps Robolectric's native decoder
 * off worker threads (docs/UPSTREAM.md).
 */
class ManualExecutor : Executor {
    private val tasks = ArrayDeque<Runnable>()

    /** Decodes submitted so far (coalesced requests submit none). */
    var submitted = 0
        private set

    override fun execute(command: Runnable) {
        submitted++
        tasks.addLast(command)
    }

    /**
     * Runs queued decodes and delivers their results through the main looper (then [onIdle]),
     * repeating until no decode is queued: re-requests made by delivered callbacks run too.
     */
    fun settle(onIdle: () -> Unit = {}) {
        do {
            while (tasks.isNotEmpty()) tasks.removeFirst().run()
            shadowOf(Looper.getMainLooper()).idle()
            onIdle()
        } while (tasks.isNotEmpty())
    }
}
