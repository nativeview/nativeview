package io.github.nativeview.modules.toggle;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.Switch;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.toggle}: mounts a
 * real {@link android.widget.Switch} (subtag {@code 0}) when standalone or a child-hosting
 * {@link FrameLayout} (subtag {@code 1}) when visual children exist, applies {@code tint} via
 * {@code trackTintList}/{@code thumbTintList}, honors {@code disabled || coreDisabled}, guards
 * programmatic {@code setChecked} so it never fires recursive events, tracks focus/resize, and
 * routes clicks through {@code NvSceneRenderer.bindPress}.
 */
public final class NvToggleAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_SWITCH = 0;
    static final int SUBTAG_CONTAINER = 1;

    private static final float DISABLED_OPACITY = 0.5f;
    private static final int UNCHECKED_TRACK_ARGB = Color.argb(96, 142, 142, 147);
    private static final int[][] CHECKED_STATES = new int[][] {
        new int[] {android.R.attr.state_checked},
        new int[0],
    };

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvToggleTables.Toggle.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return ToggleCanvasPainter.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER
                : SUBTAG_SWITCH;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof FrameLayout ? (FrameLayout) view : null;
    }

    @Override
    public boolean watchesChildren() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle() {
        return true;
    }

    @Override
    public boolean ownsVisualStyle(int subtag) {
        return subtag == SUBTAG_SWITCH;
    }

    @Override
    public boolean handlesPress() {
        return true;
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
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final float d = sanitizeDensity(density);
        final View view;
        final Switch sw;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            sw = null;
        } else {
            sw = new Switch(context);
            sw.setShowText(false);
            sw.setMinWidth(0);
            sw.setMinimumWidth(0);
            sw.setMinHeight(0);
            sw.setMinimumHeight(0);
            sw.setSwitchMinWidth(0);
            sw.setThumbTintList(ColorStateList.valueOf(Color.WHITE));
            view = sw;
        }

        final NodeState state = new NodeState(view, sw, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (sw != null) {
            sw.setOnCheckedChangeListener((buttonView, isChecked) -> {
                if (state.syncing || reconcileDepth != 0) return;
                // Keep controlled Switch state strictly synced with Rust until Rust publishes
                // the next frame; user clicks dispatch a single Press via NvSceneRenderer.bindPress.
                if (isChecked != state.checked) {
                    state.syncing = true;
                    try {
                        buttonView.setChecked(state.checked);
                    } finally {
                        state.syncing = false;
                    }
                }
            });
            state.layoutListener = (v, left, top, right, bottom, ol, ot, or, ob) -> {
                final int wPx = right - left;
                final int hPx = bottom - top;
                if (wPx == (or - ol) && hPx == (ob - ot)) return;
                if (wPx > 0 && hPx > 0 && state.density > 0f) {
                    state.widthDp = wPx / state.density;
                    state.heightDp = hPx / state.density;
                    applyGeometryClamp(state);
                }
            };
            sw.addOnLayoutChangeListener(state.layoutListener);
        }

        applyRow(state, nodeId, scene, table, host, d);
        return view;
    }

    @Override
    public void sync(
            View view,
            int nodeId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean full) {
        final NodeState state = states.get(nodeId);
        if (state == null || state.view != view) return;
        applyRow(state, nodeId, scene, table, host, sanitizeDensity(density));
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NodeState state = states.remove(nodeId);
        if (state != null) {
            state.detach();
        } else if (view != null) {
            if (view instanceof Switch) ((Switch) view).setOnCheckedChangeListener(null);
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }

    @Override
    public void clear() {
        for (NodeState state : states.values()) {
            state.detach();
        }
        states.clear();
    }

    private void applyRow(
            NodeState st, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density) {
        st.host = host;
        st.density = density;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final boolean checked = table.bool(row, NvToggleTables.Toggle.CHECKED);
        final boolean disabled = table.bool(row, NvToggleTables.Toggle.DISABLED);
        final String label = scene.text(table, row, NvToggleTables.Toggle.LABEL);
        final boolean hasTint = table.isPresent(row, NvToggleTables.Toggle.TINT);
        final int tintRgba = hasTint ? table.color(row, NvToggleTables.Toggle.TINT) : 0;
        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);
        final boolean effectiveDisabled = disabled || coreDisabled;

        int visBg = 0;
        int visBorderColor = 0;
        float visBorderWidth = 0f;
        float visRadius = 0f;
        boolean hasExplicitOpacity = false;
        float visOpacity = 1f;
        if (tables.visual != null) {
            final int vr = scene.rowOf(tables.visual, nodeIndex);
            if (vr >= 0) {
                visBg = tables.visual.color(vr, NvTables.Visual.BACKGROUND);
                visBorderColor = tables.visual.color(vr, NvTables.Visual.BORDER_COLOR);
                visBorderWidth = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_WIDTH), 0f));
                visRadius = Math.max(
                        0f, SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f));
                final float rawOp = SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f);
                if (rawOp >= 0f && rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
            }
        }

        final View view = st.view;
        st.checked = checked;
        st.effectiveDisabled = effectiveDisabled;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        if (view.isClickable() != enabled) view.setClickable(enabled);
        applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.toggle == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final Switch sw = st.toggle;
        st.syncing = true;
        try {
            if (sw.isChecked() != checked) {
                sw.setChecked(checked);
            }
        } finally {
            st.syncing = false;
        }

        final CharSequence currentText = sw.getText();
        if (!label.contentEquals(currentText == null ? "" : currentText)) {
            sw.setText(label);
        }

        final int checkedTrackArgb = hasTint
                ? Rgba.toArgb(tintRgba)
                : Rgba.toArgb(ToggleCanvasPainter.DEFAULT_CHECKED_TINT_RGBA);
        final int uncheckedTrackArgb = Rgba.a(visBg) > 0 ? Rgba.toArgb(visBg) : UNCHECKED_TRACK_ARGB;
        if (!st.tintStyled
                || st.lastCheckedTrackArgb != checkedTrackArgb
                || st.lastUncheckedTrackArgb != uncheckedTrackArgb) {
            sw.setTrackTintList(new ColorStateList(
                    CHECKED_STATES, new int[] {checkedTrackArgb, uncheckedTrackArgb}));
            sw.setThumbTintList(ColorStateList.valueOf(Color.WHITE));
            st.lastCheckedTrackArgb = checkedTrackArgb;
            st.lastUncheckedTrackArgb = uncheckedTrackArgb;
            st.tintStyled = true;
        }

        final float alpha = hasExplicitOpacity ? visOpacity : (enabled ? 1f : DISABLED_OPACITY);
        if (sw.getAlpha() != alpha) {
            sw.setAlpha(alpha);
        }

        final boolean hasBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        st.resolvedRadiusDp = visRadius;
        if (hasBorder) {
            final int borderArgb = Rgba.toArgb(visBorderColor);
            final int strokePx = Math.max(1, Math.round(visBorderWidth * density));
            final GradientDrawable bg = st.background;
            if (!st.bgStyled || st.lastStrokePx != strokePx || st.lastBorderArgb != borderArgb) {
                bg.setColor(Color.TRANSPARENT);
                bg.setStroke(strokePx, borderArgb);
                st.lastStrokePx = strokePx;
                st.lastBorderArgb = borderArgb;
            }
            st.bgStyled = true;
            if (sw.getBackground() != bg) {
                sw.setBackground(bg);
            }
            applyGeometryClamp(st);
        } else if (st.bgStyled) {
            sw.setBackground(null);
            st.bgStyled = false;
            st.lastRadiusBits = -1;
        }
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.toggle == null || !st.bgStyled) return;
        final float maxRadiusDp = (st.widthDp > 0f && st.heightDp > 0f)
                ? Math.min(st.widthDp, st.heightDp) * 0.5f
                : st.resolvedRadiusDp;
        final float radiusPx = Math.min(st.resolvedRadiusDp, maxRadiusDp) * st.density;
        final int radiusBits = Float.floatToRawIntBits(radiusPx);
        if (st.lastRadiusBits != radiusBits) {
            st.background.setCornerRadius(radiusPx);
            st.lastRadiusBits = radiusBits;
        }
    }

    private static void applyFocusable(View view, boolean focusable) {
        if (Build.VERSION.SDK_INT >= 26) {
            final int mode = focusable ? View.FOCUSABLE : View.NOT_FOCUSABLE;
            if (view.getFocusable() != mode) view.setFocusable(mode);
        } else if (view.isFocusable() != focusable) {
            view.setFocusable(focusable);
        }
        if (view.isFocusableInTouchMode() != focusable) {
            view.setFocusableInTouchMode(focusable);
        }
    }

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final View view;
        final Switch toggle;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        boolean checked;
        boolean effectiveDisabled;
        boolean syncing;
        boolean tintStyled;
        boolean bgStyled;
        int lastCheckedTrackArgb;
        int lastUncheckedTrackArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;

        NodeState(View view, Switch toggle, int subtag, FrameHost host, float density) {
            this.view = view;
            this.toggle = toggle;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            if (toggle != null) {
                toggle.setOnCheckedChangeListener(null);
                if (layoutListener != null) {
                    toggle.removeOnLayoutChangeListener(layoutListener);
                    layoutListener = null;
                }
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
