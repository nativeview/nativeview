package io.github.nativeview.showcase

import io.github.nativeview.host.EventRingReader
import io.github.nativeview.host.EventRingWriter
import io.github.nativeview.host.FrameHost
import io.github.nativeview.host.Key64
import io.github.nativeview.host.generated.NvRuntimeAbi
import java.nio.BufferOverflowException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * In-process [FrameHost] for showcases that build their scene frames themselves (no native
 * runtime): serves typed resources stored with [put] and hands every event batch the renderer
 * sends to [onEvents].
 */
open class LocalFrameHost : FrameHost {
    private val payloads = HashMap<Int, ByteArray>()
    private val kinds = HashMap<Int, Key64>()
    private var lastKind: Key64 = Key64.ZERO

    /** Stores [bytes] of [kind] as resource [id]; `true` when its content changed. */
    fun put(id: Int, kind: Key64, bytes: ByteArray): Boolean {
        val prev = payloads[id]
        payloads[id] = bytes
        kinds[id] = kind
        return prev == null || !prev.contentEquals(bytes)
    }

    fun remove(id: Int) {
        payloads.remove(id)
        kinds.remove(id)
    }

    open fun clear() {
        payloads.clear()
        kinds.clear()
        lastKind = Key64.ZERO
    }

    /** Handles one decoded event batch. */
    protected open fun onEvents(events: EventRingReader) {}

    override fun dispatchesSynchronously(): Boolean = true

    override fun pressHit(x: Float, y: Float): Long = FrameHost.PRESS_HIT_UNKNOWN

    override fun scrollBy(nodeId: Int, dx: Float, dy: Float): Int = NvRuntimeAbi.STATUS_OK

    override fun send(writer: FrameHost.EventWriter): Int {
        val ring = encodeRing(writer)
        onEvents(EventRingReader().attach(ring.buffer(), 0, ring.length()))
        return NvRuntimeAbi.STATUS_OK
    }

    override fun resource(id: Int): ByteBuffer? {
        val bytes = payloads[id]
        if (bytes == null) {
            lastKind = Key64.ZERO
            return null
        }
        lastKind = kinds[id] ?: Key64.ZERO
        return ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
    }

    override fun resourceKind(): Key64 = lastKind

    private companion object {
        const val INITIAL_RING_BYTES = 4096
        const val MAX_RING_BYTES = 262_144

        /** Writes the batch into a ring that grows until it fits. */
        fun encodeRing(writer: FrameHost.EventWriter): EventRingWriter {
            var capacity = INITIAL_RING_BYTES
            while (true) {
                val ring = EventRingWriter(ByteBuffer.allocate(capacity), 1)
                try {
                    writer.write(ring)
                    return ring
                } catch (overflow: BufferOverflowException) {
                    if (capacity >= MAX_RING_BYTES) throw overflow
                    capacity *= 4
                }
            }
        }
    }
}
