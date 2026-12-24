package io.github.nativeview.http

import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import kotlin.contracts.ExperimentalContracts
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

/** A lock that holders can wait on for others to change the guarded state. */
internal class Monitor {
    val lock = ReentrantLock()
    private val changed = lock.newCondition()

    /** Both waits release the lock meanwhile and may return early, so callers recheck their condition. */
    fun await() = changed.await()

    fun await(millis: Long) {
        changed.await(millis, TimeUnit.MILLISECONDS)
    }

    fun wakeAll() = changed.signalAll()
}

@OptIn(ExperimentalContracts::class)
internal inline fun <T> Monitor.hold(block: () -> T): T {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    return lock.withLock(block)
}

/** Like [hold] for blocks that wait: a raised [signal] ends their waits, after which they recheck. */
@OptIn(ExperimentalContracts::class)
internal inline fun <T> Monitor.holdAwake(signal: StopSignal, block: () -> T): T {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    val wake = { hold { wakeAll() } }
    signal.onStop(wake)
    try {
        return hold(block)
    } finally {
        signal.removeHook(wake)
    }
}
