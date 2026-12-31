package io.github.nativeview.host;

import java.nio.ByteBuffer;
import java.util.function.Function;

/**
 * What a frame consumer (a retained renderer) calls on its runtime surface: the acquired frame's
 * resources and the input it sends back. {@link RuntimeSurface} implements it over
 * {@code libnv_runtime}; renderer suites implement it with fakes, so renderers never depend on
 * the native surface itself.
 */
public interface FrameHost extends EventSink {
    /** Writes one or more events into the surface's ring. */
    interface EventWriter {
        void write(EventRingWriter ring);
    }

    /**
     * {@code true} while a local app runs: {@link #send} (outside a frame) returns only after the
     * app handled the events and the frame they caused was consumed, so the app's verdict is final
     * (a controlled input whose value did not change rejected the edit). {@code false} while
     * paired: the server answers in a later frame, or never.
     */
    boolean dispatchesSynchronously();

    /**
     * {@link #pressHit}: the runtime could not answer (inside a frame, a failed call, a closed
     * surface). {@link OverlaySlab#pressOutcome} then skips the press policy: an unknown hit is
     * never "outside every overlay".
     */
    long PRESS_HIT_UNKNOWN = -1L;

    /**
     * The deepest painted raw {@code NodeId} at surface point {@code (x, y)} (logical points),
     * unsigned ({@code 0}: nothing painted), or {@link #PRESS_HIT_UNKNOWN}: the press hit of the
     * top-layer press policy ({@link OverlaySlab#pressOutcome}; the
     * {@code nativeview_layout::top_layer_press} host contract).
     */
    long pressHit(float x, float y);

    /** Tells the runtime that a native scroll has brought {@code nodeId} to {@code (x, y)}; a {@code STATUS_*} code. */
    int scrollTo(int nodeId, float x, float y);

    /**
     * Whether the runtime has {@code nodeId} at {@code (x, y)} because of the last {@link #scrollTo}. A frame with that place
     * repeats what the view has told, and people can be further already: the view stays. Any other place is one that the
     * runtime chose since, and the view goes there, whoever scrolls it.
     */
    default boolean hasScrolledTo(int nodeId, float x, float y) { return false; }

    /** {@code true} when {@link #sendEx} runs core raw-pointer resolution (native runtime). */
    default boolean handlesRawPointer() {
        return false;
    }

    /** Reports live OS gesture settings ({@code 0} keeps {@code GESTURE_POLICY} defaults). */
    default int setGestureSettings(
            float touchSlopDp, float mouseDragSlopPx, int longPressMs, int doubleTapMs, float minFlingDpS) {
        return io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_OK;
    }

    /** Forwards live OS {@code prefers-reduced-motion} ({@code true} = reduce). */
    default int setReducedMotion(boolean reduced) {
        return io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_OK;
    }

    /**
     * Advances focus in {@code direction} ({@code NvRuntimeAbi.FOCUS_DIR_*}) from
     * {@code currentFocused} ({@code 0}: unfocused) under the surface's installed
     * {@code FocusTraversalPolicy}, writing {@code outTarget[0]} and {@code outFlags[0]}.
     */
    default int focusTraverse(
            int currentFocused, int direction, int flags, int[] outTarget, int[] outFlags) {
        if (outTarget != null && outTarget.length > 0) outTarget[0] = 0;
        if (outFlags != null && outFlags.length > 0) outFlags[0] = 0;
        return io.github.nativeview.host.generated.NvRuntimeAbi.STATUS_UNSUPPORTED;
    }

    /**
     * What {@code read} finds in the scene that is on the screen, for a question that comes between two
     * frames, such as where a gesture ends. {@code null} inside a frame, without a scene, or once
     * closed. The reader is gone after the call, so the answer must own its values, and {@code read}
     * must not call this surface.
     */
    default <T> T readScene(Function<SceneReader, T> read) {
        return null;
    }

    /**
     * Bytes of resource {@code id} in the frame being consumed (the caller may move its position),
     * or {@code null} outside a frame / for dead ids; the kind lands in {@link #resourceKind}.
     */
    ByteBuffer resource(int id);

    /** Kind of the resource last returned by {@link #resource(int)}. */
    Key64 resourceKind();

    /**
     * Resource {@code id} read by {@code decode}, or {@code null} when it is missing or not of
     * {@code kind}. The bytes are gone after the frame, so the result of {@code decode} must own its values.
     */
    default <T> T resource(int id, Key64 kind, Function<ByteBuffer, T> decode) {
        final ByteBuffer bytes = resource(id);
        return bytes != null && kind.equals(resourceKind()) ? decode.apply(bytes) : null;
    }

    /** Copies bytes of resource {@code id} from {@code host} when its kind matches {@code expectedKind}, else {@code null}. */
    static byte[] copyResource(FrameHost host, int id, Key64 expectedKind) {
        if (id == 0 || host == null) return null;
        final ByteBuffer buf = host.resource(id);
        if (buf == null || !expectedKind.equals(host.resourceKind())) return null;
        final byte[] out = new byte[buf.remaining()];
        buf.duplicate().get(out);
        return out;
    }
}
