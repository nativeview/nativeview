package io.github.nativeview.showcase

import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.Key64
import java.nio.ByteOrder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalFrameHostTest {
    private val kind = Key64.of("nv.res.test")

    @Test
    fun servesStoredResourcesWithTheirKind() {
        val host = LocalFrameHost()
        assertTrue(host.put(7, kind, byteArrayOf(1, 0, 0, 0)))
        val buf = host.resource(7)!!
        assertEquals(ByteOrder.LITTLE_ENDIAN, buf.order())
        assertEquals(1, buf.getInt(0))
        assertEquals(kind, host.resourceKind())
        assertNull(host.resource(8))
        assertEquals(Key64.ZERO, host.resourceKind())
    }

    @Test
    fun putReportsContentChangesOnly() {
        val host = LocalFrameHost()
        assertTrue(host.put(1, kind, byteArrayOf(1, 2)))
        assertFalse(host.put(1, kind, byteArrayOf(1, 2)))
        assertTrue(host.put(1, kind, byteArrayOf(1, 3)))
        host.remove(1)
        assertNull(host.resource(1))
        assertTrue(host.put(1, kind, byteArrayOf(1, 3)))
        host.clear()
        assertNull(host.resource(1))
    }

    @Test
    fun growsTheRingUntilAnOversizedBatchFits() {
        var seen = -1
        val host = object : LocalFrameHost() {
            override fun onEvents(events: EventRingReader) {
                seen = events.count()
            }
        }
        val count = 400
        host.send { ring -> repeat(count) { ring.press(1 shl 24 or 2, it.toLong(), 0f, 0f) } }
        assertEquals(count, seen)
    }
}
