package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvJniFrame;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.BufferOverflowException;
import java.nio.ByteBuffer;
import java.util.Arrays;
import java.util.function.Function;
import java.util.function.IntSupplier;

/**
 * Package-private event ring, deferred scroll, tick clock, and growable scene-slab buffer owned by
 * {@link RuntimeSurface}.
 */
final class SurfaceBuffers {
    private long[] header = new long[NvJniFrame.headerLen(RuntimeSurface.INITIAL_TABLE_CAPACITY)];
    private ByteBuffer[] slabs = new ByteBuffer[NvJniFrame.slabsLen(RuntimeSurface.INITIAL_TABLE_CAPACITY)];
    private final SceneReader reader = new SceneReader();
    /** Reads between frames, so that {@link #reader} keeps what the last frame left in it. */
    private SceneReader between;
    private final int[] tickOut = new int[3];
    private final long[] kind = new long[1];
    private final float[] scrollOut = new float[2];
    private final float[] measureOut = new float[4];
    private final DirectScratch scratch = new DirectScratch();
    private final ByteBuffer[] emittedSlabs = new ByteBuffer[2];
    private final int[] emittedCounts = new int[3];
    private final EventRingReader emittedReader = new EventRingReader();
    private final long clockOriginNanos = System.nanoTime();
    private long lastTickNanos;
    private boolean hasLastTick;
    private EventRingWriter ring;
    /** Where views have scrolled to during a frame. */
    private final NodePoints deferredScrolls = new NodePoints();
    /** What the runtime answered when views told it where they are. */
    private final NodePoints scrolled = new NodePoints();

    SurfaceBuffers(int surfaceId) {
        this.ring = allocRing(RuntimeSurface.INITIAL_RING_BYTES, surfaceId);
    }

    private static EventRingWriter allocRing(int cap, int surfaceId) {
        try {
            final ByteBuffer raw = ByteBuffer.allocateDirect(cap + NvAbi.EVENT_ALIGN);
            final int alignOff = NativeRuntime.directBufferAlignOffset(raw, NvAbi.EVENT_ALIGN);
            if (alignOff >= 0) return EventRingWriter.forDirectSlabs(raw, alignOff, surfaceId);
        } catch (UnsatisfiedLinkError ignored) {
        }
        return new EventRingWriter(ByteBuffer.allocateDirect(cap), surfaceId);
    }

    EventRingWriter ring() { return ring; }
    SceneReader reader() { return reader; }
    long[] header() { return header; }
    ByteBuffer[] slabs() { return slabs; }
    ByteBuffer stageBytes(byte[] bytes) { return scratch.of(bytes); }
    Key64 resourceKind() { return Key64.of(kind[0]); }

    int tickAndSchedule(long handle, SurfaceRenderQueue renders) {
        tickOut[0] = 0; tickOut[1] = NvRuntimeAbi.TICK_DEMAND_IDLE; tickOut[2] = 0;
        final long nowNanos = System.nanoTime();
        final int st = NativeRuntime.tickEx(handle, tickSeconds(nowNanos), elapsedMs(clockOriginNanos, nowNanos), tickOut);
        if (st != NvRuntimeAbi.STATUS_OK) { hasLastTick = false; renders.schedule(NvRuntimeAbi.TICK_DEMAND_IDLE, 0); return -1; }
        final int demand = tickOut[1];
        if (demand != NvRuntimeAbi.TICK_DEMAND_NEXT_FRAME) hasLastTick = false;
        renders.schedule(demand, tickOut[2]);
        return tickOut[0];
    }

    private float tickSeconds(long now) {
        final boolean hadPrev = hasLastTick; final long prev = lastTickNanos;
        lastTickNanos = now; hasLastTick = true;
        return hadPrev ? clampTickSeconds(now - prev) : 0f;
    }

    static long elapsedMs(long originNanos, long nowNanos) { final long diff = nowNanos - originNanos; return diff <= 0L ? 0L : diff / 1_000_000L; }
    static float clampTickSeconds(long deltaNanos) { return deltaNanos <= 0L ? 0f : Math.min(deltaNanos / 1e9f, RuntimeSurface.MAX_TICK_SECONDS); }

    static int mapTrimMemoryLevel(int androidTrimLevel) {
        if (androidTrimLevel >= 80 || androidTrimLevel == 15) return NvAbi.MEMORY_PRESSURE_CRITICAL;
        if (androidTrimLevel >= 20) return NvAbi.MEMORY_PRESSURE_BACKGROUND;
        return androidTrimLevel >= 5 ? NvAbi.MEMORY_PRESSURE_MODERATE : 0;
    }

    int writeEventBatch(FrameHost.EventWriter writer, boolean inFrame, IntSupplier flushBeforeGrow) {
        final int count = ring.count(), arenaLength = ring.arenaLength();
        try {
            writer.write(ring);
            return NvRuntimeAbi.STATUS_OK;
        } catch (BufferOverflowException e) {
            ring.truncate(count, arenaLength);  // the batch is all-or-nothing
            final int st = inFrame || count == 0 ? NvRuntimeAbi.STATUS_OK : flushBeforeGrow.getAsInt();
            if (st != NvRuntimeAbi.STATUS_OK) return st;
            return growAndRetry(writer) ? NvRuntimeAbi.STATUS_OK : NvRuntimeAbi.STATUS_INVALID_ARG;
        } catch (RuntimeException e) {
            ring.truncate(count, arenaLength);
            throw e;
        }
    }

    int dispatchRing(long handle, boolean useEx, int[] out, int[] outDisposition) {
        try {
            if (ring.isDirectSlabs()) {
                return useEx
                        ? NativeRuntime.dispatchEventSlabsEx(
                                handle, ring.eventsBuffer(), ring.eventsByteOffset(), ring.count(),
                                ring.arenaBuffer(), ring.arenaLength(), out, outDisposition)
                        : NativeRuntime.dispatchEventSlabs(
                                handle, ring.eventsBuffer(), ring.eventsByteOffset(), ring.count(),
                                ring.arenaBuffer(), ring.arenaLength(), out);
            }
            return useEx
                    ? NativeRuntime.dispatchEventsEx(handle, ring.buffer(), ring.length(), out, outDisposition)
                    : NativeRuntime.dispatchEvents(handle, ring.buffer(), ring.length(), out);
        } finally { ring.reset(); }
    }

    static void splitDispositionWord(int[] outDisposition) {
        if (outDisposition == null || outDisposition.length == 0) return;
        // The C ABI word carries the disposition in its low byte and `POINTER_OUTCOME_*` above it.
        final int word = outDisposition[0];
        outDisposition[0] = word & NvRuntimeAbi.INPUT_DISPOSITION_MASK;
        if (outDisposition.length > 1) outDisposition[1] = word & ~NvRuntimeAbi.INPUT_DISPOSITION_MASK;
    }

    static void resetDisposition(int[] outDisposition) {
        if (outDisposition == null || outDisposition.length == 0) return;
        outDisposition[0] = NvRuntimeAbi.INPUT_DISPOSITION_PASS_THROUGH;
        if (outDisposition.length > 1) outDisposition[1] = 0;
    }

    boolean growAndRetry(FrameHost.EventWriter writer) {
        for (int cap = ring.capacity() * 2; cap <= RuntimeSurface.MAX_RING_BYTES; cap *= 2) {
            final EventRingWriter grown;
            if (ring.isDirectSlabs()) {
                final ByteBuffer raw = ByteBuffer.allocateDirect(cap + NvAbi.EVENT_ALIGN);
                final int alignOff = NativeRuntime.directBufferAlignOffset(raw, NvAbi.EVENT_ALIGN);
                grown = alignOff >= 0 ? ring.copyTo(raw, alignOff, true) : ring.copyTo(raw, EventRingWriter.HEADER_SIZE, false);
            } else {
                grown = ring.copyTo(ByteBuffer.allocateDirect(cap));
            }
            final int count = grown.count(), arenaLength = grown.arenaLength();
            try {
                writer.write(grown);
                ring = grown;
                return true;
            } catch (BufferOverflowException retry) {
                grown.truncate(count, arenaLength);  // still too small: double again
            }
        }
        return false;
    }

    int drainEmittedInto(long handle, EventRingReader reader) {
        emittedSlabs[0] = null;
        emittedSlabs[1] = null;
        emittedCounts[0] = NvRuntimeAbi.STATUS_OK;
        emittedCounts[1] = 0;
        emittedCounts[2] = 0;
        final int st = NativeRuntime.drainEmittedEventsDirect(handle, emittedSlabs, emittedCounts);
        if (st == NvRuntimeAbi.STATUS_OK && emittedCounts[1] > 0) {
            final ByteBuffer ev = emittedSlabs[0] != null ? emittedSlabs[0].order(java.nio.ByteOrder.LITTLE_ENDIAN) : null;
            final ByteBuffer ar = emittedSlabs[1] != null ? emittedSlabs[1].order(java.nio.ByteOrder.LITTLE_ENDIAN) : null;
            reader.attachSlabs(ev, emittedCounts[1], ar, emittedCounts[2]);
        } else {
            reader.detach();
        }
        emittedSlabs[0] = null;
        emittedSlabs[1] = null;
        return st;
    }

    int drainEmittedToListener(long handle, RuntimeSurface.EmittedEventReaderConsumer listener) {
        final int st = drainEmittedInto(handle, emittedReader);
        if (st == NvRuntimeAbi.STATUS_OK && emittedReader.count() > 0) {
            try {
                listener.onEmittedEvents(emittedReader);
            } finally {
                emittedReader.detach();
            }
        }
        return st;
    }

    /** Moves the runtime's {@code nodeId} to {@code (x, y)}, right after the frame if there is one: its last place counts. */
    int scrollTo(long handle, boolean inFrame, int nodeId, float x, float y) {
        if (inFrame) {
            deferredScrolls.put(nodeId, x, y);
            return NvRuntimeAbi.STATUS_OK;
        }
        final int status = NativeRuntime.scrollTo(handle, nodeId, x, y, scrollOut);
        if (status == NvRuntimeAbi.STATUS_OK) scrolled.put(nodeId, scrollOut[0], scrollOut[1]);
        return status;
    }

    /** {@link FrameHost#hasScrolledTo}. The runtime has not heard yet of what was told during a frame. */
    boolean hasScrolledTo(int nodeId, float x, float y) {
        if (deferredScrolls.indexOf(nodeId) >= 0) return true;
        final int at = scrolled.indexOf(nodeId);
        return at >= 0 && scrolled.x(at) == x && scrolled.y(at) == y;
    }

    boolean replayDeferredScrolls(long handle) {
        final int count = deferredScrolls.count();
        for (int i = 0; i < count; i++) scrollTo(handle, false, deferredScrolls.id(i), deferredScrolls.x(i), deferredScrolls.y(i));
        deferredScrolls.clear();
        return count > 0;
    }

    int acquireScene(long handle) {
        header[NvJniFrame.H_TABLE_COUNT] = 0L;
        int acq = NativeRuntime.acquireScene(handle, header, slabs);
        if (acq == NvRuntimeAbi.STATUS_INVALID_ARG) {
            final int needed = (int) Math.min(header[NvJniFrame.H_TABLE_COUNT], NvJniFrame.MAX_TABLES);
            if (needed > 0 && (header.length < NvJniFrame.headerLen(needed) || slabs.length < NvJniFrame.slabsLen(needed))) {
                final int cap = Math.min(NvJniFrame.MAX_TABLES, Math.max(needed, RuntimeSurface.INITIAL_TABLE_CAPACITY));
                header = new long[NvJniFrame.headerLen(cap)];
                slabs = new ByteBuffer[NvJniFrame.slabsLen(cap)];
                acq = NativeRuntime.acquireScene(handle, header, slabs);
            }
        }
        return acq;
    }

    /** Ends a frame. What does not scroll any more in it has nothing left to repeat. */
    void detachAndReleaseScene(long handle) {
        for (int at = scrolled.count() - 1; at >= 0; at--) if (reader.scrollIndexOf(scrolled.id(at)) < 0) scrolled.removeAt(at);
        release(handle, reader);
    }

    <T> T readScene(long handle, Function<SceneReader, T> read) {
        if (acquireScene(handle) != NvRuntimeAbi.STATUS_OK) return null;
        if (between == null) between = new SceneReader();
        try {
            return read.apply(between.attach(header, slabs));
        } catch (SceneException malformed) {
            return null;
        } finally {
            release(handle, between);
        }
    }

    private void release(long handle, SceneReader reader) {
        final int packedTables = (int) Math.max(0L, Math.min(header[NvJniFrame.H_TABLE_COUNT], NvJniFrame.MAX_TABLES));
        reader.detach();
        Arrays.fill(slabs, 0, Math.min(slabs.length, NvJniFrame.slabsLen(packedTables)), null);
        NativeRuntime.releaseScene(handle);
    }

    SurfaceMeasure measureSurface(long handle, float minW, float minH, float maxW, float maxH, int flags) {
        if (NativeRuntime.measureSurface(handle, minW, minH, maxW, maxH, flags, measureOut) != NvRuntimeAbi.STATUS_OK) return null;
        return new SurfaceMeasure(measureOut[0], measureOut[1], measureOut[2], measureOut[3]);
    }

    ByteBuffer resource(long handle, boolean inFrame, int id) {
        kind[0] = 0L;
        if (!inFrame || handle == 0L) return null;
        return NativeRuntime.resource(handle, id, kind);
    }
}
