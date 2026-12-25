package io.github.nativeview.host;

import java.nio.Buffer;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * {@link NvTransport} over {@link NativeRuntime}'s JNI layer (Android and JVM 11+). Requests,
 * replies, late results, and events cross as direct {@link ByteBuffer}s, never as {@code byte[]}.
 */
public final class JniNvTransport extends NativeTransport {
    private static final class JniFrame extends Frame {
        private final ByteBuffer requestScratch = direct(SCRATCH_BYTES);
        private final ByteBuffer replyScratch = direct(SCRATCH_BYTES);
        private final int[] replyLength = new int[1];
        private final long[] requestId = new long[1];
        private ByteBuffer request;
        private int requestLength;
        private ByteBuffer reply = replyScratch;

        private static ByteBuffer direct(int bytes) {
            return ByteBuffer.allocateDirect(bytes).order(ByteOrder.LITTLE_ENDIAN);
        }

        @Override
        void putRequest(byte[] bytes) {
            requestLength = bytes.length;
            if (bytes.length == 0) {
                request = null;
            } else if (bytes.length <= SCRATCH_BYTES) {
                ((Buffer) requestScratch).clear();
                requestScratch.put(bytes);
                request = requestScratch;
            } else {
                request = HybridRuntime.directBuffer(bytes);
            }
        }

        @Override void reserveReply(int bytes) { reply = direct(bytes); }
        @Override int replyCapacity() { return reply.capacity(); }
        @Override long replyLength() { return replyLength[0]; }
        @Override long requestId() { return requestId[0]; }

        @Override
        ByteBuffer reply(int length) {
            // Through `Buffer`: `--release 11` would link covariant overrides older Android lacks.
            ((Buffer) reply).clear();
            ((Buffer) reply).limit(length);
            return reply.order(ByteOrder.LITTLE_ENDIAN);
        }

        @Override
        void recycle() {
            request = null;
            reply = replyScratch;
        }
    }

    private final long runtimeHandle;

    public JniNvTransport(long runtimeHandle) {
        this(runtimeHandle, nextOwnerTag());
    }

    public JniNvTransport(long runtimeHandle, long ownerTag) {
        super(ownerTag);
        this.runtimeHandle = runtimeHandle;
    }

    @Override
    Frame newFrame() {
        return new JniFrame();
    }

    @Override
    int invoke(int serviceId, int methodId, Frame frame) {
        final JniFrame f = (JniFrame) frame;
        return NativeRuntime.invokeHostService(
                runtimeHandle, ownerTag(), serviceId, methodId,
                f.request, f.requestLength, f.reply, f.reply.capacity(), f.replyLength);
    }

    @Override
    int invokeAsync(int serviceId, int methodId, Frame frame, NativeRuntime.HostInvokeCompletion onComplete) {
        final JniFrame f = (JniFrame) frame;
        f.requestId[0] = 0L;
        return NativeRuntime.invokeHostServiceAsync(
                runtimeHandle, ownerTag(), serviceId, methodId,
                f.request, f.requestLength, f.reply, f.reply.capacity(), f.replyLength, f.requestId, onComplete);
    }

    @Override
    void cancel(long requestId) {
        NativeRuntime.cancelHostRequest(runtimeHandle, ownerTag(), requestId);
    }

    @Override
    void setEventCallback(boolean installed) {
        NativeRuntime.setHostEventCallback(runtimeHandle, installed ? this::dispatchEvent : null);
    }
}
