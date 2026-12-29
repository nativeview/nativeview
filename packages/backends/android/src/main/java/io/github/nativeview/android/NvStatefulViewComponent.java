package io.github.nativeview.android;

import android.app.Dialog;
import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.CompoundButton;
import android.widget.FrameLayout;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;

import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.Map;
import java.util.function.BiConsumer;
import java.util.function.BooleanSupplier;
import java.util.function.Consumer;

/**
 * Base of native-view components that keep one {@link NodeState} per mounted node: indexes states
 * by node id and by root view, routes {@code sync} to {@link #applyRow} with a sanitized density,
 * detaches on unmount / clear, counts reconcile depth (listeners ignore host-driven changes while
 * it is non-zero), and reports focus-within changes of composite controls.
 */
public abstract class NvStatefulViewComponent<S extends NvStatefulViewComponent.NodeState>
        implements NvAndroidNativeViewComponent {
    protected final Map<Integer, S> states = new HashMap<>();
    protected final IdentityHashMap<View, S> byView = new IdentityHashMap<>();
    protected final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    protected int reconcileDepth;

    /** Per-node state; {@link #view} is the mounted root view. */
    public abstract static class NodeState {
        public final View view;
        /** {@link #view}'s context. */
        public final Context context;
        public FrameHost host;
        public float density;
        public boolean effectiveDisabled;
        public boolean hasFocus;
        public boolean appliedFallbackLabel;
        public boolean syncing;
        public View.OnLayoutChangeListener layoutListener;
        public View.OnAttachStateChangeListener attachListener;
        public Dialog activeDialog;
        /** Laid-out size in dp (0 before the first layout). */
        public float widthDp;
        public float heightDp;
        /** Corner radius the style asks for, before clamping to the laid-out size. */
        public float resolvedRadiusDp;
        private int lastRadiusBits = -1;
        private Runnable pendingBlurCheck;

        protected NodeState(View view, FrameHost host, float density) {
            this.view = view;
            this.context = view.getContext();
            this.host = host;
            this.density = density;
        }

        /** {@code radiusDp} clamped to half the shorter laid-out side, in px. */
        public final float clampedRadiusPx(float radiusDp) {
            final float maxDp = widthDp > 0f && heightDp > 0f ? Math.min(widthDp, heightDp) * 0.5f : radiusDp;
            return Math.min(radiusDp, maxDp) * density;
        }

        /** Rounds {@code background} by the clamped {@link #resolvedRadiusDp}; true when the radius changed. */
        public final boolean applyClampedRadius(GradientDrawable background) {
            final float radiusPx = clampedRadiusPx(resolvedRadiusDp);
            final int bits = Float.floatToRawIntBits(radiusPx);
            if (lastRadiusBits == bits) return false;
            background.setCornerRadius(radiusPx);
            lastRadiusBits = bits;
            return true;
        }

        /** Forces the next {@link #applyClampedRadius} to set the radius (e.g. after a new background). */
        public final void invalidateRadius() {
            lastRadiusBits = -1;
        }

        /** Releases listeners and transient UI; the state is dropped afterwards. */
        public abstract void detach();

        /** Safely dismisses {@link #activeDialog} if showing (ignoring teardown window races). */
        public final void dismissDialog() {
            final Dialog d = activeDialog;
            activeDialog = null;
            if (d != null && d.isShowing()) { try { d.dismiss(); } catch (IllegalArgumentException ignored) {} }
        }

        /** Dismisses any dialog, removes tracked layout/attach listeners from {@code target}, and clears root click/focus listeners. */
        protected final void detachControl(View target) {
            dismissDialog();
            if (target != null && layoutListener != null) { target.removeOnLayoutChangeListener(layoutListener); layoutListener = null; }
            if (target != null && attachListener != null) { target.removeOnAttachStateChangeListener(attachListener); attachListener = null; }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }

        /** Runs {@code check} after pending focus moves settle, replacing an earlier pending check. */
        public final void scheduleBlurCheck(Runnable check) {
            cancelPendingBlurCheck();
            pendingBlurCheck = () -> {
                pendingBlurCheck = null;
                check.run();
            };
            view.post(pendingBlurCheck);
        }

        public final void cancelPendingBlurCheck() {
            if (pendingBlurCheck != null) {
                view.removeCallbacks(pendingBlurCheck);
                pendingBlurCheck = null;
            }
        }

        /**
         * Uses {@code label} as {@code target}'s content description while the node has no
         * {@code nv.accessibility} label, without overwriting a description set elsewhere.
         */
        public final void applyFallbackLabel(
                View target, SceneReader scene, SceneSemantics.Tables tables, int nodeIndex, String label) {
            final int ar = tables.accessibility != null ? scene.rowOf(tables.accessibility, nodeIndex) : -1;
            if (ar >= 0 && !scene.text(tables.accessibility, ar, NvTables.Accessibility.LABEL).isEmpty()) {
                appliedFallbackLabel = false;
            } else if (!label.isEmpty()) {
                final CharSequence current = target.getContentDescription();
                if (current == null || appliedFallbackLabel) {
                    if (current == null || !label.contentEquals(current)) target.setContentDescription(label);
                    appliedFallbackLabel = true;
                }
            } else if (appliedFallbackLabel) {
                target.setContentDescription(null);
                appliedFallbackLabel = false;
            }
        }
    }

    /** Applies the node's current row to {@code state} ({@code density} already sanitized). */
    protected abstract void applyRow(
            S state, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density);

    /**
     * Marks {@code state} for reload when it reads resource {@code resourceId}; true re-applies its
     * row. Default: no resources.
     */
    protected boolean invalidateResource(S state, int resourceId) {
        return false;
    }

    @Override
    public void onDirtyResource(int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {
        if (resourceId == 0) return;
        final float d = NvControlViews.sanitizeDensity(density);
        for (Map.Entry<Integer, S> entry : states.entrySet()) {
            if (invalidateResource(entry.getValue(), resourceId)) {
                applyRow(entry.getValue(), entry.getKey(), scene, table, host, d);
            }
        }
    }

    /** Registers a freshly mounted node's state. */
    protected final S track(int nodeId, S state) {
        states.put(nodeId, state);
        byView.put(state.view, state);
        return state;
    }

    /** Releases listeners of a view unmounted without tracked state (default: click and focus). */
    protected void detachUntracked(View view) {
        view.setOnClickListener(null);
        view.setOnFocusChangeListener(null);
    }

    /**
     * Focus moved into or out of the node's view tree: sends {@code focus} on the first gain and
     * {@code blur} once focus has settled outside {@link NodeState#view}.
     */
    protected final void onFocusWithinChanged(S st, int nodeId, boolean gained) {
        if (reconcileDepth != 0 || st.host == null) return;
        if (gained) {
            st.cancelPendingBlurCheck();
            if (!st.hasFocus && st.view.isEnabled() && !st.effectiveDisabled
                    && !NvControlViews.isSubtreeDisabled(st.view)) {
                st.hasFocus = true;
                st.host.send(r -> r.focus(nodeId, NvControlViews.nowUs()));
            }
        } else if (st.hasFocus) {
            st.scheduleBlurCheck(() -> {
                if (reconcileDepth != 0 || st.host == null || !st.hasFocus || st.view.hasFocus()) return;
                st.hasFocus = false;
                st.host.send(r -> r.blur(nodeId, NvControlViews.nowUs()));
            });
        }
    }

    @Override
    public void onReconcileStart() {
        reconcileDepth++;
    }

    @Override
    public void onReconcileEnd() {
        if (reconcileDepth > 0) reconcileDepth--;
    }

    @Override
    public void sync(
            View view, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density, boolean full) {
        final S state = states.get(nodeId);
        if (state == null || state.view != view) return;
        applyRow(state, nodeId, scene, table, host, NvControlViews.sanitizeDensity(density));
    }

    @Override
    public void unmount(View view, int nodeId) {
        final S state = states.remove(nodeId);
        if (state != null) {
            byView.remove(state.view);
            state.detach();
        } else if (view != null) {
            byView.remove(view);
            detachUntracked(view);
        }
    }

    /** Factory for dialog-trigger control states constructed by {@link #mountDialogTrigger}. */
    @FunctionalInterface
    protected interface TriggerStateFactory<S> {
        S create(View view, Button button, int subtag, FrameHost host, float density);
    }

    /** Mounts a dialog-trigger control (or child-hosting {@link FrameLayout} container) with shared focus, click, detach, and layout wiring. */
    protected final View mountDialogTrigger(
            Context context, int nodeId, int subtag, boolean isContainer, boolean focusableInTouchMode,
            SceneReader scene, TableReader table, FrameHost host, float density,
            TriggerStateFactory<S> factory, BiConsumer<S, Integer> onOpen, Consumer<S> clamp) {
        final float d = NvControlViews.sanitizeDensity(density);
        final Button button = isContainer ? null : new Button(context);
        final View view = button != null ? button : new FrameLayout(context);
        final S st = factory.create(view, button, subtag, host, d);
        track(nodeId, st);
        bindFocus(view, st, nodeId, true);
        if (button != null) {
            button.setAllCaps(false); button.setIncludeFontPadding(false); button.setStateListAnimator(null);
            button.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
            button.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
            button.setMaxLines(1); button.setEllipsize(TextUtils.TruncateAt.END);
            button.setMinWidth(0); button.setMinimumWidth(0); button.setMinHeight(0); button.setMinimumHeight(0);
            if (!focusableInTouchMode) button.setFocusableInTouchMode(false);
            button.setOnClickListener(v -> { if (reconcileDepth == 0 && !st.effectiveDisabled && !NvControlViews.isSubtreeDisabled(v)) onOpen.accept(st, nodeId); });
            st.attachListener = new View.OnAttachStateChangeListener() {
                @Override public void onViewAttachedToWindow(View v) {}
                @Override public void onViewDetachedFromWindow(View v) { st.dismissDialog(); }
            };
            button.addOnAttachStateChangeListener(st.attachListener);
            if (clamp != null) bindLayoutClamp(button, st, clamp);
        }
        applyRow(st, nodeId, scene, table, host, d);
        return view;
    }

    /** Wires focus/blur forwarding on {@code view}, gating focus gains on enabled state and reconcile depth. */
    protected final void bindFocus(View view, S st, int nodeId, boolean checkSubtree) {
        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || st.host == null) return;
            if (hasFocus && v.isEnabled() && !st.effectiveDisabled && (!checkSubtree || !NvControlViews.isSubtreeDisabled(v))) {
                st.host.send(r -> r.focus(nodeId, NvControlViews.nowUs()));
            } else if (!hasFocus) st.host.send(r -> r.blur(nodeId, NvControlViews.nowUs()));
        });
    }

    /** Tracks layout-box size changes in dp on {@code target} and invokes {@code clamp} when size changes. */
    protected final void bindLayoutClamp(View target, S st, Consumer<S> clamp) {
        st.layoutListener = (v, l, t, r, b, ol, ot, or, ob) -> {
            final int wPx = r - l, hPx = b - t;
            if ((wPx == (or - ol) && hPx == (ob - ot)) || wPx <= 0 || hPx <= 0 || st.density <= 0f) return;
            st.widthDp = wPx / st.density; st.heightDp = hPx / st.density;
            clamp.accept(st);
        };
        target.addOnLayoutChangeListener(st.layoutListener);
    }

    /** Wires controlled checked-state revert + swipe/keyboard press dispatch and layout clamping on a {@link CompoundButton}. */
    protected final void bindControlledCheck(
            CompoundButton btn, S st, int nodeId, BooleanSupplier expected, BooleanSupplier inPerformClick, Consumer<S> clamp) {
        btn.setOnCheckedChangeListener((bv, isChecked) -> {
            if (st.syncing || reconcileDepth != 0) return;
            final boolean want = expected.getAsBoolean();
            if (isChecked != want) {
                st.syncing = true;
                try { bv.setChecked(want); } finally { st.syncing = false; }
                if (!inPerformClick.getAsBoolean() && !st.effectiveDisabled && !NvControlViews.isSubtreeDisabled(bv) && st.host != null) {
                    st.host.send(r -> r.press(nodeId, NvControlViews.nowUs(), st.widthDp * 0.5f, st.heightDp * 0.5f));
                }
            }
        });
        bindLayoutClamp(btn, st, clamp);
    }

    /** Returns {@code containerSubtag} when the node has visual children, else {@code controlSubtag}. */
    protected static int controlSubtag(
            SceneReader scene, int nodeIndex, int controlSubtag, int containerSubtag) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return SceneSemantics.hasVisualChildren(scene, nodeIndex, layout) ? containerSubtag : controlSubtag;
    }

    @Override
    public void clear() {
        for (S state : states.values()) state.detach();
        states.clear();
        byView.clear();
    }
}
