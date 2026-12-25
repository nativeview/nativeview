package io.github.nativeview.android.internal;

import android.graphics.Canvas;
import android.graphics.Path;
import android.graphics.RecordingCanvas;
import android.graphics.RenderNode;
import android.graphics.Shader;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.ViewTreeObserver;

import io.github.nativeview.android.NvFilterEffects;
import io.github.nativeview.host.generated.NvFilterListView;

import java.util.Objects;

/**
 * {@code Visual::backdrop_filter} on Android Views (API 31+): what is painted behind the view
 * (ancestor backgrounds and the siblings drawn before it, at every level up to the root) is
 * recorded into a {@link RenderNode}, filtered with the stage chain's {@link
 * android.graphics.RenderEffect} (blurs clamp at the edges), and drawn under the view's own
 * background, clipped to its rounded box. Views drawn after (on top of) the view are not part of
 * the backdrop, like CSS. The recording is refreshed before every frame the window draws
 * ({@link ViewTreeObserver.OnPreDrawListener}), so it follows animations behind the view without
 * invalidating anything itself. Below API 31 there is no {@code RenderEffect} and nothing is drawn.
 */
final class NvViewBackdrop {
    private NvViewBackdrop() {}

    /** Per-view backdrop state reused across frames. */
    static final class State {
        NvFilterListView applied;
        float density, radiusPx;
        RenderNode node;
        ViewTreeObserver.OnPreDrawListener preDraw;
        ViewTreeObserver observer;
        final Path clip = new Path();
        final int[] at = new int[2];
        final int[] from = new int[2];
    }

    /** Applies the decoded backdrop chain {@code next} ({@code null}: none) and the box radius to {@code view}. */
    static void apply(View view, State st, NvFilterListView next, float density, float radiusPx) {
        if (Build.VERSION.SDK_INT < 31) return;
        if (next == null && st.applied == null) return; // Most boxes: leaves them undrawn.
        final boolean changed = !Objects.equals(next, st.applied) || st.density != density || st.radiusPx != radiusPx;
        if (!changed) return;
        st.applied = next;
        st.density = density;
        st.radiusPx = radiusPx;
        if (next == null) {
            detach(st);
            st.node = null;
        } else {
            if (st.node == null) st.node = new RenderNode("nv.backdrop_filter");
            st.node.setRenderEffect(NvFilterEffects.renderEffect(next, density, Shader.TileMode.CLAMP));
            attach(view, st);
        }
        view.setWillNotDraw(false);
        view.invalidate();
    }

    /** Draws the filtered backdrop; called first in the view's {@link View#draw(Canvas)}. */
    static void draw(View view, State st, Canvas c) {
        if (Build.VERSION.SDK_INT < 31 || st.node == null || !c.isHardwareAccelerated()) return;
        if (st.preDraw == null) attach(view, st);
        if (!st.node.hasDisplayList()) record(view, st);
        final int w = view.getWidth(), h = view.getHeight();
        if (w <= 0 || h <= 0) return;
        st.clip.rewind();
        final float r = Math.min(st.radiusPx, Math.min(w, h) / 2f);
        st.clip.addRoundRect(0f, 0f, w, h, r, r, Path.Direction.CW);
        final int save = c.save();
        c.clipPath(st.clip);
        c.drawRenderNode(st.node);
        c.restoreToCount(save);
    }

    /** Stops refreshing (the view left the window or lost its backdrop). */
    static void detach(State st) {
        if (st.observer != null && st.observer.isAlive() && st.preDraw != null) st.observer.removeOnPreDrawListener(st.preDraw);
        st.observer = null;
        st.preDraw = null;
    }

    private static void attach(View view, State st) {
        if (st.preDraw != null || !view.isAttachedToWindow()) return;
        st.observer = view.getViewTreeObserver();
        st.preDraw = () -> {
            if (st.node != null && view.isAttachedToWindow() && view.isShown()) record(view, st);
            return true;
        };
        st.observer.addOnPreDrawListener(st.preDraw);
    }

    /** Records what is painted behind {@code view} into {@code st.node}, in the view's coordinates. */
    private static void record(View view, State st) {
        final int w = view.getWidth(), h = view.getHeight();
        if (w <= 0 || h <= 0) return;
        st.node.setPosition(0, 0, w, h);
        final RecordingCanvas rc = st.node.beginRecording(w, h);
        try {
            view.getLocationInWindow(st.at);
            drawBehind(rc, view, st);
        } finally {
            st.node.endRecording();
        }
    }

    /** Draws every ancestor's background and the siblings before the path to {@code view}. */
    private static void drawBehind(Canvas c, View view, State st) {
        View child = view;
        ViewParent p = view.getParent();
        // Collect the chain bottom-up, then paint top-down (root first).
        final java.util.ArrayList<View> chain = new java.util.ArrayList<>();
        while (p instanceof ViewGroup) {
            chain.add(child);
            child = (View) p;
            p = child.getParent();
        }
        chain.add(child);
        for (int level = chain.size() - 1; level >= 1; level--) {
            final ViewGroup parent = (ViewGroup) chain.get(level);
            final View onPath = chain.get(level - 1);
            if (parent.getVisibility() != View.VISIBLE || parent.getAlpha() <= 0f) return;
            parent.getLocationInWindow(st.from);
            final int save = c.save();
            c.translate(st.from[0] - st.at[0], st.from[1] - st.at[1]);
            final Drawable bg = parent.getBackground();
            if (bg != null) {
                bg.setBounds(0, 0, parent.getWidth(), parent.getHeight());
                bg.draw(c);
            }
            c.translate(-parent.getScrollX(), -parent.getScrollY());
            final int n = parent.getChildCount();
            for (int i = 0; i < n; i++) {
                final View sib = parent.getChildAt(i);
                if (sib == onPath) break;
                if (sib.getVisibility() != View.VISIBLE || sib.getAlpha() <= 0f) continue;
                final int s = c.save();
                c.translate(sib.getLeft(), sib.getTop());
                if (!sib.getMatrix().isIdentity()) c.concat(sib.getMatrix());
                if (sib.getAlpha() < 1f) c.saveLayerAlpha(0f, 0f, sib.getWidth(), sib.getHeight(), Math.round(sib.getAlpha() * 255f));
                sib.draw(c);
                c.restoreToCount(s);
            }
            c.restoreToCount(save);
        }
    }
}
