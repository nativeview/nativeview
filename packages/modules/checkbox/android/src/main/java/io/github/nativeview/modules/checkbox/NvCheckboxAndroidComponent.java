package io.github.nativeview.modules.checkbox;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.RectF;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.CheckBox;
import android.widget.FrameLayout;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxPolicy;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.checkbox}: mounts a
 * controlled {@link android.widget.CheckBox} (subtag {@code 0}) supporting tri-state
 * ({@code Unchecked}, {@code Checked}, {@code Indeterminate}) with custom indeterminate dash
 * drawable, single-source {@link NvCheckboxPolicy} tinting, fallback {@code contentDescription},
 * or a child-hosting {@link FrameLayout} (subtag {@code 1}) when visual children exist.
 */
public final class NvCheckboxAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_CHECKBOX = 0;
    static final int SUBTAG_CONTAINER = 1;

    private static final int[][] CHECKED_STATES = new int[][] {
        new int[] {android.R.attr.state_checked},
        new int[0],
    };

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvCheckboxTables.Checkbox.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        return CheckboxModel.hasVisualChildren(scene, nodeIndex, layout)
                ? SUBTAG_CONTAINER
                : SUBTAG_CHECKBOX;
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
        return subtag == SUBTAG_CHECKBOX;
    }

    @Override
    public boolean handlesPress() {
        return true;
    }

    @Override
    public boolean hasLeafMeasurer() {
        return true;
    }

    @Override
    public boolean measureLeaf(
            Context context,
            float density,
            float fontScale,
            NativeRuntime.TextMeasurer textMeasurer,
            LeafMeasure.Input in,
            float[] outWh) {
        final float sz = (float) NvCheckboxPolicy.CHECKBOX_BOX_SIZE_PX;
        return LeafMeasure.fixedBox(in, sz, sz, outWh);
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
        final NvCheckBox cb;
        final Drawable defaultDrawable;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            cb = null;
            defaultDrawable = null;
        } else {
            cb = new NvCheckBox(context);
            cb.setMinWidth(0);
            cb.setMinimumWidth(0);
            cb.setMinHeight(0);
            cb.setMinimumHeight(0);
            cb.setPadding(0, 0, 0, 0);
            cb.setGravity(Gravity.CENTER);
            defaultDrawable = cb.getButtonDrawable();
            view = cb;
        }

        final NodeState state = new NodeState(view, cb, defaultDrawable, subtag, host, d);
        states.put(nodeId, state);

        view.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (cb != null) {
            cb.setOnCheckedChangeListener((buttonView, isChecked) -> {
                if (state.syncing || reconcileDepth != 0) return;
                final boolean expectedChecked = state.checkboxState == CheckboxState.CHECKED;
                if (isChecked != expectedChecked) {
                    state.syncing = true;
                    try {
                        buttonView.setChecked(expectedChecked);
                    } finally {
                        state.syncing = false;
                    }
                    if (!cb.inPerformClick
                            && !state.effectiveDisabled
                            && !isSubtreeDisabled(buttonView)
                            && state.host != null) {
                        state.host.send(
                                r -> r.press(nodeId, nowUs(), state.widthDp * 0.5f, state.heightDp * 0.5f));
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
            cb.addOnLayoutChangeListener(state.layoutListener);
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
            if (view instanceof CheckBox) ((CheckBox) view).setOnCheckedChangeListener(null);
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

        final int cbState = CheckboxModel.clampState(table.u32(row, NvCheckboxTables.Checkbox.STATE));
        final boolean disabled = table.bool(row, NvCheckboxTables.Checkbox.DISABLED);
        final String label = scene.text(table, row, NvCheckboxTables.Checkbox.LABEL);
        final boolean hasTint = table.isPresent(row, NvCheckboxTables.Checkbox.TINT);
        final int tintRgba = hasTint ? table.color(row, NvCheckboxTables.Checkbox.TINT) : 0;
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
                final float rawOp = Math.max(
                        0f,
                        Math.min(
                                1f,
                                SceneSemantics.finite(tables.visual.f32(vr, NvTables.Visual.OPACITY), 1f)));
                if (rawOp < 1f) {
                    hasExplicitOpacity = true;
                    visOpacity = rawOp;
                }
            }
        }

        final View view = st.view;
        st.checkboxState = cbState;
        st.effectiveDisabled = effectiveDisabled;
        final boolean enabled = !effectiveDisabled;
        if (view.isEnabled() != enabled) view.setEnabled(enabled);
        if (view.isClickable() != enabled) view.setClickable(enabled);
        applyFocusable(view, enabled && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.checkBox == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : CheckboxModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final NvCheckBox cb = st.checkBox;
        final boolean checked = cbState == CheckboxState.CHECKED;
        final boolean indeterminate = cbState == CheckboxState.INDETERMINATE;
        st.syncing = true;
        try {
            if (cb.isChecked() != checked) {
                cb.setChecked(checked);
            }
        } finally {
            st.syncing = false;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            final CharSequence targetStateDesc = indeterminate ? "Partially checked" : null;
            if (!charsEqual(cb.getStateDescription(), targetStateDesc)) {
                cb.setStateDescription(targetStateDesc);
            }
        }

        final boolean hasA11yLabel = tables.accessibility != null
                && scene.rowOf(tables.accessibility, nodeIndex) >= 0
                && !scene.text(
                                tables.accessibility,
                                scene.rowOf(tables.accessibility, nodeIndex),
                                NvTables.Accessibility.LABEL)
                        .isEmpty();
        if (hasA11yLabel) {
            st.appliedFallbackLabel = false;
        } else if (!label.isEmpty()) {
            final CharSequence curDesc = cb.getContentDescription();
            if (curDesc == null || st.appliedFallbackLabel) {
                if (curDesc == null || !label.contentEquals(curDesc)) {
                    cb.setContentDescription(label);
                }
                st.appliedFallbackLabel = true;
            }
        } else if (st.appliedFallbackLabel) {
            cb.setContentDescription(null);
            st.appliedFallbackLabel = false;
        }

        final int accentArgb = Rgba.toArgb(CheckboxModel.accentRgba(hasTint, tintRgba));
        final int uncheckedArgb = (visBorderWidth > 0f && Rgba.a(visBorderColor) > 0)
                ? Rgba.toArgb(visBorderColor)
                : Rgba.toArgb((int) NvCheckboxPolicy.CHECKBOX_BORDER_RGBA);
        final int checkArgb = Rgba.toArgb((int) NvCheckboxPolicy.CHECKBOX_CHECK_RGBA);
        final float radiusDp = visRadius > 0f ? visRadius : (float) NvCheckboxPolicy.CHECKBOX_RADIUS_PX;

        if (indeterminate) {
            if (!st.showingIndeterminate
                    || st.lastAccentArgb != accentArgb
                    || st.lastIndeterminateDensityBits != Float.floatToRawIntBits(density)
                    || st.lastIndeterminateRadiusBits != Float.floatToRawIntBits(radiusDp)) {
                st.indeterminateDrawable.configure(accentArgb, checkArgb, radiusDp, density);
                st.lastAccentArgb = accentArgb;
                st.lastIndeterminateDensityBits = Float.floatToRawIntBits(density);
                st.lastIndeterminateRadiusBits = Float.floatToRawIntBits(radiusDp);
            }
            if (!st.showingIndeterminate || cb.getButtonDrawable() != st.indeterminateDrawable) {
                cb.setButtonTintList(null);
                cb.setButtonDrawable(st.indeterminateDrawable);
                st.showingIndeterminate = true;
                st.tintStyled = false;
            }
        } else {
            if (st.showingIndeterminate) {
                cb.setButtonDrawable(st.defaultButtonDrawable);
                st.showingIndeterminate = false;
                st.tintStyled = false;
            }
            if (!st.tintStyled
                    || st.lastAccentArgb != accentArgb
                    || st.lastUncheckedArgb != uncheckedArgb) {
                cb.setButtonTintList(new ColorStateList(
                        CHECKED_STATES, new int[] {accentArgb, uncheckedArgb}));
                st.lastAccentArgb = accentArgb;
                st.lastUncheckedArgb = uncheckedArgb;
                st.tintStyled = true;
            }
        }

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : CheckboxModel.DISABLED_OPACITY);
        if (cb.getAlpha() != alpha) {
            cb.setAlpha(alpha);
        }

        final boolean hasBgFill = Rgba.a(visBg) > 0;
        final boolean hasBorder = visBorderWidth > 0f && Rgba.a(visBorderColor) > 0;
        st.resolvedRadiusDp = visRadius;
        if (hasBgFill || hasBorder) {
            final int fillArgb = hasBgFill ? Rgba.toArgb(visBg) : Color.TRANSPARENT;
            final int borderArgb = hasBorder ? Rgba.toArgb(visBorderColor) : Color.TRANSPARENT;
            final int strokePx = hasBorder ? Math.max(1, Math.round(visBorderWidth * density)) : 0;
            final GradientDrawable bg = st.background;
            if (!st.bgStyled
                    || st.lastBgFillArgb != fillArgb
                    || st.lastStrokePx != strokePx
                    || st.lastBorderArgb != borderArgb) {
                bg.setColor(fillArgb);
                bg.setStroke(strokePx, borderArgb);
                st.lastBgFillArgb = fillArgb;
                st.lastStrokePx = strokePx;
                st.lastBorderArgb = borderArgb;
            }
            st.bgStyled = true;
            if (cb.getBackground() != bg) {
                cb.setBackground(bg);
            }
            applyGeometryClamp(st);
        } else if (st.bgStyled) {
            cb.setBackground(null);
            st.bgStyled = false;
            st.lastRadiusBits = -1;
        }
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.checkBox == null || !st.bgStyled) return;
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
        if (view.isFocusableInTouchMode()) {
            view.setFocusableInTouchMode(false);
        }
    }

    private static boolean isSubtreeDisabled(View view) {
        for (View v = view; v != null; ) {
            if (!v.isEnabled()) return true;
            final ViewParent p = v.getParent();
            v = p instanceof View ? (View) p : null;
        }
        return false;
    }

    private static boolean charsEqual(CharSequence a, CharSequence b) {
        if (a == b) return true;
        if (a == null || b == null) return false;
        return a.toString().equals(b.toString());
    }

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NvCheckBox extends CheckBox {
        boolean inPerformClick;

        NvCheckBox(Context context) {
            super(context);
        }

        @Override
        public boolean performClick() {
            inPerformClick = true;
            try {
                return super.performClick();
            } finally {
                inPerformClick = false;
            }
        }
    }

    /** Programmatic rounded box + centered dash drawable for {@code CheckboxState.INDETERMINATE}. */
    static final class IndeterminateDrawable extends Drawable {
        private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Paint dashPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final RectF boxRect = new RectF();
        private int sizePx = NvCheckboxPolicy.CHECKBOX_BOX_SIZE_PX;
        private float radiusPx = NvCheckboxPolicy.CHECKBOX_RADIUS_PX;
        private float density = 1f;
        private int baseFillArgb = Rgba.toArgb((int) NvCheckboxPolicy.CHECKBOX_ACCENT_RGBA);
        private int baseDashArgb = Rgba.toArgb((int) NvCheckboxPolicy.CHECKBOX_CHECK_RGBA);
        private int alpha = 255;

        IndeterminateDrawable() {
            fillPaint.setStyle(Paint.Style.FILL);
            dashPaint.setStyle(Paint.Style.STROKE);
            dashPaint.setStrokeCap(Paint.Cap.ROUND);
        }

        void configure(int accentArgb, int dashArgb, float radiusDp, float density) {
            final float d = sanitizeDensity(density);
            this.density = d;
            this.sizePx = Math.max(1, Math.round(NvCheckboxPolicy.CHECKBOX_BOX_SIZE_PX * d));
            this.radiusPx = Math.max(0f, radiusDp * d);
            this.baseFillArgb = accentArgb;
            this.baseDashArgb = dashArgb;
            fillPaint.setColor(accentArgb);
            dashPaint.setColor(dashArgb);
            invalidateSelf();
        }

        int accentArgb() {
            return baseFillArgb;
        }

        float dashStrokeWidthPx(float boxSizePx) {
            final float minStroke = 1.5f * density;
            final float maxStroke = 3.0f * density;
            return Math.min(Math.max(minStroke, Math.min(maxStroke, boxSizePx * 0.12f)), boxSizePx * 0.25f);
        }

        @Override
        public int getIntrinsicWidth() {
            return sizePx;
        }

        @Override
        public int getIntrinsicHeight() {
            return sizePx;
        }

        @Override
        public void draw(Canvas canvas) {
            final Rect b = getBounds();
            final float w = b.width() > 0 ? b.width() : sizePx;
            final float h = b.height() > 0 ? b.height() : sizePx;
            final float sz = Math.min(w, h);
            if (sz <= 0f) return;
            final float ox = b.left + (w - sz) * 0.5f;
            final float oy = b.top + (h - sz) * 0.5f;
            final float r = Math.min(radiusPx, sz * 0.5f);
            fillPaint.setColor(baseFillArgb);
            fillPaint.setAlpha(((baseFillArgb >>> 24) * alpha + 127) / 255);
            dashPaint.setColor(baseDashArgb);
            dashPaint.setAlpha(((baseDashArgb >>> 24) * alpha + 127) / 255);
            dashPaint.setStrokeWidth(dashStrokeWidthPx(sz));
            boxRect.set(ox, oy, ox + sz, oy + sz);
            canvas.drawRoundRect(boxRect, r, r, fillPaint);
            final float midY = oy + sz * 0.5f;
            canvas.drawLine(ox + sz * 0.25f, midY, ox + sz * 0.75f, midY, dashPaint);
        }

        @Override
        public void setAlpha(int alpha) {
            this.alpha = Math.max(0, Math.min(255, alpha));
            invalidateSelf();
        }

        @Override
        public void setColorFilter(ColorFilter colorFilter) {
            fillPaint.setColorFilter(colorFilter);
            dashPaint.setColorFilter(colorFilter);
            invalidateSelf();
        }

        @SuppressWarnings("deprecation")
        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    private static final class NodeState {
        final View view;
        final NvCheckBox checkBox;
        final Drawable defaultButtonDrawable;
        final IndeterminateDrawable indeterminateDrawable = new IndeterminateDrawable();
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        int checkboxState = CheckboxState.UNCHECKED;
        boolean effectiveDisabled;
        boolean syncing;
        boolean appliedFallbackLabel;
        boolean showingIndeterminate;
        boolean tintStyled;
        boolean bgStyled;
        int lastAccentArgb;
        int lastUncheckedArgb;
        int lastIndeterminateDensityBits = -1;
        int lastIndeterminateRadiusBits = -1;
        int lastBgFillArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;

        NodeState(
                View view,
                NvCheckBox checkBox,
                Drawable defaultButtonDrawable,
                int subtag,
                FrameHost host,
                float density) {
            this.view = view;
            this.checkBox = checkBox;
            this.defaultButtonDrawable = defaultButtonDrawable;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            if (checkBox != null) {
                checkBox.setOnCheckedChangeListener(null);
                if (layoutListener != null) {
                    checkBox.removeOnLayoutChangeListener(layoutListener);
                    layoutListener = null;
                }
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
