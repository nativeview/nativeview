package io.github.nativeview.android;

import android.content.Context;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;

import io.github.nativeview.android.internal.NvBoxViews;
import io.github.nativeview.host.CloseBatch;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.OverlayFocusRestore;
import io.github.nativeview.host.OverlaySlab;
import io.github.nativeview.host.generated.NvAbi;
import io.github.nativeview.host.generated.NvRuntimeAbi;

import java.lang.ref.WeakReference;
import java.util.ArrayList;

/**
 * The overlay root: resolves every gesture's first DOWN once against the open overlays
 * ({@link OverlaySlab#pressOutcome} on the runtime's press hit, the shared "hide popovers until"
 * rule) before any child sees it, and forwards raw surface pointer streams into core. The press that moves the focus is up to
 * {@link NvPressFocus}.
 */
final class NvOverlayPressLayer extends NvBoxViews.BoxFrameLayout {
    private static final int MAX_PENDING_RELEASES = 16;

    private static final class PendingRawRelease {
        final WeakReference<View> target;
        final Runnable expire;

        PendingRawRelease(View v, Runnable expire) {
            this.target = new WeakReference<>(v);
            this.expire = expire;
        }
    }

    private OverlaySlab overlays;
    private FrameHost surface;
    private float density = 1f;
    private boolean blocking;
    private boolean inside;
    private final CloseBatch closes = new CloseBatch();
    private final int[] dispOut = new int[2];
    private final float[] extScratch = new float[7];
    private final ArrayList<PendingRawRelease> pendingReleases = new ArrayList<>(4);
    private boolean rawHandledRelease;
    private boolean inRawTouchUp;
    private boolean rawClaimed;
    private boolean rawForwardedToChildren;
    private boolean rawYielded;
    private int prevButtons;
    private final NvPressFocus pressFocus;
    /** What the core answered to the samples of the touch event in progress. */
    private int rawOutcome;

    NvOverlayPressLayer(Context context, OverlayFocusRestore.FocusHost focus) {
        super(context);
        this.pressFocus = new NvPressFocus(context, focus);
    }

    void bind(OverlaySlab overlays, FrameHost surface, float density) {
        this.overlays = overlays;
        this.surface = surface;
        this.density = density;
    }

    boolean consumeRawPointerRelease(View target) {
        if (inRawTouchUp && rawHandledRelease) {
            rawHandledRelease = false;
            return true;
        }
        if (target == null || pendingReleases.isEmpty()) return false;
        for (int i = 0; i < pendingReleases.size(); ) {
            final PendingRawRelease entry = pendingReleases.get(i);
            final View v = entry.target.get();
            if (v == null) {
                removeCallbacks(entry.expire);
                pendingReleases.remove(i);
                continue;
            }
            if (v == target) {
                removeCallbacks(entry.expire);
                pendingReleases.remove(i);
                return true;
            }
            i++;
        }
        return false;
    }

    void finishRawTouchDispatch(boolean attachedToWindow, View surfaceRoot) {
        final boolean hadRelease = rawHandledRelease;
        rawHandledRelease = false;
        inRawTouchUp = false;
        if (!attachedToWindow) {
            clearPendingReleases();
            return;
        }
        if (!hadRelease) return;
        final View pressed = findPressedClickable(surfaceRoot);
        if (pressed == null) return;
        if (pendingReleases.size() >= MAX_PENDING_RELEASES) {
            final PendingRawRelease oldest = pendingReleases.remove(0);
            removeCallbacks(oldest.expire);
        }
        final PendingRawRelease[] holder = new PendingRawRelease[1];
        final Runnable expire = () -> pendingReleases.remove(holder[0]);
        holder[0] = new PendingRawRelease(pressed, expire);
        if (post(expire)) pendingReleases.add(holder[0]);
    }

    void clearRawPointerRelease() {
        inRawTouchUp = false;
        rawHandledRelease = false;
        rawYielded = false;
        clearPendingReleases();
    }

    private void clearPendingReleases() {
        for (int i = 0; i < pendingReleases.size(); i++) {
            removeCallbacks(pendingReleases.get(i).expire);
        }
        pendingReleases.clear();
    }

    private static View findPressedClickable(View v) {
        if (v == null || v.getVisibility() != View.VISIBLE) return null;
        if (v instanceof ViewGroup) {
            final ViewGroup vg = (ViewGroup) v;
            for (int i = vg.getChildCount() - 1; i >= 0; i--) {
                final View hit = findPressedClickable(vg.getChildAt(i));
                if (hit != null) return hit;
            }
        }
        return v.isPressed() && v.isClickable() ? v : null;
    }

    @Override
    protected void onDetachedFromWindow() {
        clearRawPointerRelease();
        super.onDetachedFromWindow();
    }

    static int pointerTypeOf(MotionEvent ev, int idx) {
        final int tool = ev.getToolType(idx);
        if (tool == MotionEvent.TOOL_TYPE_STYLUS || tool == MotionEvent.TOOL_TYPE_ERASER) {
            return NvAbi.POINTER_TYPE_PEN;
        }
        if (tool == MotionEvent.TOOL_TYPE_MOUSE) return NvAbi.POINTER_TYPE_MOUSE;
        return NvAbi.POINTER_TYPE_TOUCH;
    }

    private static int buttonsOf(MotionEvent ev, int kind) {
        int b = 0;
        final int bs = ev.getButtonState();
        if ((bs & MotionEvent.BUTTON_PRIMARY) != 0) b |= 1;
        if ((bs & MotionEvent.BUTTON_SECONDARY) != 0) b |= 2;
        if ((bs & MotionEvent.BUTTON_TERTIARY) != 0) b |= 4;
        if (b == 0 && (kind == NvAbi.INTERACTION_EVENT_POINTER_DOWN || kind == NvAbi.INTERACTION_EVENT_POINTER_MOVE)) {
            b = 1;
        }
        return b;
    }

    private int buttonCodeOf(MotionEvent ev, int buttons) {
        final int ab = ev.getActionButton();
        if (ab == MotionEvent.BUTTON_SECONDARY) return 2;
        if (ab == MotionEvent.BUTTON_TERTIARY) return 1;
        if (ab == MotionEvent.BUTTON_PRIMARY) return 0;
        final int changed = buttons ^ prevButtons;
        if ((changed & 2) != 0) return 2;
        if ((changed & 4) != 0) return 1;
        if ((changed & 1) != 0) return 0;
        if ((buttons & 2) != 0) return 2;
        if ((buttons & 4) != 0) return 1;
        return 0;
    }

    private int forwardPointerSample(MotionEvent ev, int idx, int kind, int button, int buttons) {
        final FrameHost s = surface;
        if (s == null || !s.handlesRawPointer()) return 0;
        final float x = ev.getX(idx) / density;
        final float y = ev.getY(idx) / density;
        final int pid = ev.getPointerId(idx);
        final int ptype = pointerTypeOf(ev, idx);
        final long tsUs = ev.getEventTime() * 1000L;
        final float pressure = ev.getPressure(idx);
        final float[] ext;
        if (pressure > 0f && Float.isFinite(pressure)) {
            extScratch[0] = Math.min(1f, Math.max(0f, pressure));
            for (int k = 1; k < 7; k++) extScratch[k] = 0f;
            ext = extScratch;
        } else {
            ext = null;
        }
        final int flags = (button & 7) << NvAbi.EVENT_FLAG_BUTTON_SHIFT;
        dispOut[0] = 0;
        dispOut[1] = 0;
        s.sendEx(r -> r.pointerRaw(kind, tsUs, x, y, pid, buttons, ptype, flags, ext), dispOut);
        NvScrubHaptics.perform(this, dispOut[1]);
        rawOutcome |= dispOut[1];
        return dispOut[1];
    }

    private boolean shouldYieldToNativePointer(MotionEvent ev, FrameHost s) {
        final OverlaySlab ov = overlays;
        if (ov == null || ov.count() == 0) return true;
        final float x = ev.getX() / density;
        final float y = ev.getY() / density;
        closes.clear();
        final long press = ov.pressOutcome(x, y, s.pressHit(x, y), closes);
        final int kind = OverlaySlab.pressKind(press);
        if (kind == OverlaySlab.PRESS_BLOCKED_BY_MODAL) return false;
        if (kind == OverlaySlab.PRESS_LIGHT_DISMISS) {
            if (OverlaySlab.pressBarrier(press)) return false;
            if (isPrimaryPress(ev)) closes.dispatchClose(s, NvSceneRenderer.now());
        }
        return true;
    }

    boolean canDeferRawMoveToNativeScroll() {
        return surface != null && surface.handlesRawPointer() && !rawClaimed && !rawYielded;
    }

    void yieldRawTouchToNativeScroll(MotionEvent ev) {
        if (rawYielded) return;
        pressFocus.taken();
        rawYielded = true;
        rawClaimed = false;
        rawHandledRelease = inRawTouchUp = false;
        prevButtons = 0;
        if (surface == null || !surface.handlesRawPointer()) return;
        for (int i = 0; i < ev.getPointerCount(); i++) {
            forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_CANCEL, 0, 0);
        }
    }

    int dispatchRawTouch(MotionEvent ev, FrameLayout surfaceRoot, ViewGroup contentRoot, NvSceneRenderer renderer) {
        pressFocus.before(ev, surface, density);
        rawOutcome = 0;
        final int answer = resolveRawTouch(ev, surfaceRoot, contentRoot, renderer);
        pressFocus.after(ev, rawOutcome, surface);
        return answer;
    }

    private int resolveRawTouch(MotionEvent ev, FrameLayout surfaceRoot, ViewGroup contentRoot, NvSceneRenderer renderer) {
        final FrameHost s = surface;
        if (s == null || !s.handlesRawPointer()) return NvOverlayLayer.RAW_PASS;
        final int action = ev.getActionMasked();
        final boolean terminal = action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL;
        if (action == MotionEvent.ACTION_DOWN) {
            rawClaimed = rawForwardedToChildren = rawYielded = false;
            rawHandledRelease = inRawTouchUp = false;
            if (NvComponentSync.ownsNativePointerAt(renderer, this, contentRoot, ev.getX(), ev.getY())
                    && shouldYieldToNativePointer(ev, s)) {
                rawYielded = true;
                return NvOverlayLayer.RAW_PASS;
            }
        } else if (rawYielded) {
            if (terminal) rawYielded = false;
            return NvOverlayLayer.RAW_PASS;
        }
        int outcome = 0;
        if (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN) {
            final int idx = ev.getActionIndex();
            final int buttons = buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_DOWN);
            final int btn = buttonCodeOf(ev, buttons);
            prevButtons = buttons;
            outcome = forwardPointerSample(ev, idx, NvAbi.INTERACTION_EVENT_POINTER_DOWN, btn, buttons);
        } else if (action == MotionEvent.ACTION_MOVE) {
            final int buttons = buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_MOVE);
            prevButtons = buttons;
            for (int i = 0; i < ev.getPointerCount(); i++) {
                outcome |= forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_MOVE, 0, buttons);
            }
        } else if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP) {
            final int idx = ev.getActionIndex();
            final int buttons = action == MotionEvent.ACTION_UP ? 0 : buttonsOf(ev, NvAbi.INTERACTION_EVENT_POINTER_UP);
            final int btn = buttonCodeOf(ev, buttons);
            prevButtons = buttons;
            outcome = forwardPointerSample(ev, idx, NvAbi.INTERACTION_EVENT_POINTER_UP, btn, buttons);
            if (action == MotionEvent.ACTION_UP && btn == 0
                    && (outcome & NvRuntimeAbi.POINTER_OUTCOME_TARGETED) != 0) {
                rawHandledRelease = true;
                inRawTouchUp = true;
            }
        } else if (action == MotionEvent.ACTION_CANCEL) {
            prevButtons = 0;
            for (int i = 0; i < ev.getPointerCount(); i++) {
                outcome |= forwardPointerSample(ev, i, NvAbi.INTERACTION_EVENT_POINTER_CANCEL, 0, 0);
            }
        }
        if ((outcome & NvRuntimeAbi.POINTER_OUTCOME_MODAL_BARRIER) != 0) {
            final boolean cancelChildren = !rawClaimed && rawForwardedToChildren;
            rawClaimed = !terminal;
            rawHandledRelease = inRawTouchUp = false;
            return cancelChildren ? NvOverlayLayer.RAW_CANCEL_CHILDREN : NvOverlayLayer.RAW_SWALLOW;
        }
        if ((outcome & (NvRuntimeAbi.POINTER_OUTCOME_CLAIMED | NvRuntimeAbi.POINTER_OUTCOME_CONSUMED)) != 0) {
            final ViewParent parent = surfaceRoot.getParent();
            if (parent != null) parent.requestDisallowInterceptTouchEvent(true);
            final boolean cancelChildren = !rawClaimed && rawForwardedToChildren;
            rawClaimed = !terminal;
            rawHandledRelease = inRawTouchUp = false;
            return cancelChildren ? NvOverlayLayer.RAW_CANCEL_CHILDREN : NvOverlayLayer.RAW_SWALLOW;
        }
        if (rawClaimed) {
            if (terminal) rawClaimed = false;
            rawHandledRelease = inRawTouchUp = false;
            return NvOverlayLayer.RAW_SWALLOW;
        }
        rawForwardedToChildren = !terminal;
        return (outcome & NvRuntimeAbi.POINTER_OUTCOME_TARGETED) != 0 ? NvOverlayLayer.RAW_KEEP : NvOverlayLayer.RAW_PASS;
    }

    void dispatchRawGenericMotion(MotionEvent ev) {
        final FrameHost s = surface;
        if (s == null || !s.handlesRawPointer()) return;
        final int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_HOVER_MOVE || action == MotionEvent.ACTION_HOVER_ENTER) {
            forwardPointerSample(ev, 0, NvAbi.INTERACTION_EVENT_POINTER_MOVE, 0, 0);
        } else if (action == MotionEvent.ACTION_HOVER_EXIT) {
            forwardPointerSample(ev, 0, NvAbi.INTERACTION_EVENT_POINTER_LEAVE, 0, 0);
        } else if (action == MotionEvent.ACTION_BUTTON_PRESS || action == MotionEvent.ACTION_BUTTON_RELEASE) {
            final int kind = action == MotionEvent.ACTION_BUTTON_PRESS
                    ? NvAbi.INTERACTION_EVENT_POINTER_DOWN : NvAbi.INTERACTION_EVENT_POINTER_UP;
            final int buttons = buttonsOf(ev, kind);
            final int btn = buttonCodeOf(ev, buttons);
            prevButtons = buttons;
            forwardPointerSample(ev, 0, kind, btn, buttons);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        final int action = ev.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            blocking = inside = false;
            final FrameHost s = surface;
            final OverlaySlab ov = overlays;
            if (ov != null && ov.count() > 0 && (s == null || !s.handlesRawPointer())) {
                final float x = ev.getX() / density;
                final float y = ev.getY() / density;
                closes.clear();
                resolve(ov.pressOutcome(x, y, s != null ? s.pressHit(x, y) : 0, closes), isPrimaryPress(ev));
            }
        }
        if (blocking) return true;
        return super.dispatchTouchEvent(ev) || inside;
    }

    /** W3C {@code isPrimary} button-0 press check (touch, stylus tip, or primary mouse button). */
    static boolean isPrimaryPress(MotionEvent ev) {
        return (ev.getButtonState() & ~MotionEvent.BUTTON_PRIMARY) == 0;
    }

    private void resolve(long press, boolean primary) {
        switch (OverlaySlab.pressKind(press)) {
            case OverlaySlab.PRESS_LIGHT_DISMISS:
                if (primary) closes.dispatchClose(surface, NvSceneRenderer.now());
                blocking = OverlaySlab.pressBarrier(press);
                break;
            case OverlaySlab.PRESS_BLOCKED_BY_MODAL:
                blocking = true;
                break;
            case OverlaySlab.PRESS_INSIDE:
                inside = true;
                break;
            default:
                break;
        }
    }
}
