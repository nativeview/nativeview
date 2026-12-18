package io.github.nativeview.showcase

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LogTest {
    @Test
    fun keepsNewestFirstWithinCapacity() {
        val log = BoundedLog<LogEntry>(3)
        for (i in 1..5) log.record("op$i", "detail", "OK")
        assertEquals(listOf(5, 4, 3), log.snapshot.map { it.sequence })
        assertEquals("op5", log.snapshot.first().action)
    }

    @Test
    fun clearKeepsSequenceMonotonic() {
        val log = BoundedLog<ResultLogEntry>(2)
        log.record("a", isError = false)
        log.record("b", isError = true)
        log.clear()
        assertTrue(log.snapshot.isEmpty())
        log.record("c", isError = false)
        assertEquals(listOf(ResultLogEntry(3, "c", false)), log.snapshot)
    }

    @Test
    fun snapshotIsDetachedFromLaterWrites() {
        val log = BoundedLog<LogEntry>(4)
        log.record("a", "", "OK")
        val before = log.snapshot
        log.record("b", "", "OK")
        assertEquals(1, before.size)
    }

    @Test
    fun formatsHexAndEmpty() {
        assertEquals("(empty)", formatHex(ByteArray(0)))
        assertEquals("00 7F FF", formatHex(byteArrayOf(0, 0x7F, -1)))
    }

    @Test
    fun namesStatusCodes() {
        assertEquals("STATUS_-77", statusName(-77))
        assertEquals("boom", formatDirectError(IllegalStateException("boom")))
        assertEquals("IllegalStateException", formatDirectError(IllegalStateException()))
    }
}
