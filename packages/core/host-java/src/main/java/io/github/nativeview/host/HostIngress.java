package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import java.nio.ByteBuffer;

/**
 * The cross-thread ingress of one {@link RuntimeSurface} ({@link RuntimeSurface#hostIngress}):
 * host request completions, unsolicited host events, host channel messages and the Direct-FFI
 * token / push events. Unlike the surface, any thread may call these; each reads the native handle
 * under the surface's handle lock, so none races {@link RuntimeSurface#close} (a closed surface
 * answers {@code STATUS_INVALID_ARG}). Allocation-free apart from what the JNI layer copies.
 */
public final class HostIngress {
    private final RuntimeSurface surface;

    HostIngress(RuntimeSurface surface) {
        this.surface = surface;
    }

    /** Cross-thread safe: completes a {@code PENDING} host request (direct buffer {@code [0..length)}) without racing {@link RuntimeSurface#close}. */
    public int completeHostRequest(long requestId, int hostStatus, ByteBuffer payload, int length) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.completeHostRequest(h, requestId, hostStatus, payload, length);
        }
    }

    /** Cross-thread safe: completes a {@code PENDING} host request without racing {@link RuntimeSurface#close} (zero off-heap allocation). */
    public int completeHostRequest(long requestId, int hostStatus, byte[] payload) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.completeHostRequest(h, requestId, hostStatus, payload);
        }
    }

    /** Cross-thread safe: pushes an unsolicited host event (direct buffer {@code [0..length)}) without racing {@link RuntimeSurface#close}. */
    public int pushHostEvent(int serviceId, int eventId, ByteBuffer payload, int length) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.pushHostEvent(h, serviceId, eventId, payload, length);
        }
    }

    /** Cross-thread safe: pushes an unsolicited host event without racing {@link RuntimeSurface#close} (zero off-heap allocation). */
    public int pushHostEvent(int serviceId, int eventId, byte[] payload) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.pushHostEvent(h, serviceId, eventId, payload);
        }
    }

    /** Cross-thread safe: publishes an inbound host channel message (direct buffer {@code [0..length)}) without racing {@link RuntimeSurface#close}. */
    public int publishHostChannel(int channelId, int flags, ByteBuffer payload, int length) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.publishHostChannel(h, channelId, flags, payload, length);
        }
    }

    /** Cross-thread safe: publishes an inbound host channel message without racing {@link RuntimeSurface#close} (zero off-heap allocation). */
    public int publishHostChannel(int channelId, int flags, byte[] payload) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.publishHostChannel(h, channelId, flags, payload);
        }
    }

    /**
     * Reads the active attached app's Direct-FFI {@code (surface_id, reload_gen)} token into
     * {@code outToken[0..2)} ({@code [0, 0]} when detached).
     */
    public int directSurfaceToken(int[] outToken) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvRuntimeAbi.STATUS_INVALID_ARG
                    : NativeRuntime.directSurfaceToken(h, outToken);
        }
    }

    /** Cross-thread safe: emits a Direct-FFI push event into {@code DirectEventHub}. */
    public int directEventEmit(int surfaceId, int reloadGen, int serviceId, int eventId, int flags, byte[] payload) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvAbi.MOD_INVALID_ARG
                    : NativeRuntime.directEventEmit(h, surfaceId, reloadGen, serviceId, eventId, flags, payload);
        }
    }

    /** Cross-thread safe: zero-copy direct-buffer variant of {@link #directEventEmit}. */
    public int directEventEmit(
            int surfaceId, int reloadGen, int serviceId, int eventId, int flags, ByteBuffer payload, int length) {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? NvAbi.MOD_INVALID_ARG
                    : NativeRuntime.directEventEmit(h, surfaceId, reloadGen, serviceId, eventId, flags, payload, length);
        }
    }

    /** Cross-thread safe: packed Direct-FFI surface token ({@code 0L} when closed/detached). */
    public long directSurfaceTokenPacked() {
        synchronized (surface.handleLock) {
            final long h = surface.handle;
            return h == 0L ? 0L : NativeRuntime.directSurfaceTokenPacked(h);
        }
    }
}
