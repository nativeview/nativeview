package io.github.nativeview.modules.slider;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.widget.FrameLayout;
import android.widget.SeekBar;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.Rgba;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.slider.generated.NvSliderPolicy;
import io.github.nativeview.modules.slider.generated.NvSliderTables;

import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.slider}: mounts a
 * real {@link android.widget.SeekBar} (subtag {@code 0} horizontal, subtag {@code 2} vertical via
 * {@link SliderHostView}) mapped across {@code [min, max]} with step quantization, single-source
 * {@link NvSliderPolicy} tinting, RTL mirroring (horizontal only), keyboard/TalkBack {@code CHANGE}
 * + {@code COMMIT}, controlled snapback, and a child-hosting {@link FrameLayout} (subtag {@code 1})
 * when visual children exist.
 */
public final class NvSliderAndroidComponent implements NvAndroidNativeViewComponent {
    static final int SUBTAG_SEEKBAR_HORIZONTAL = 0;
    static final int SUBTAG_CONTAINER = 1;
    static final int SUBTAG_SEEKBAR_VERTICAL = 2;

    private final Map<Integer, NodeState> states = new HashMap<>();
    private final SceneSemantics.Tables tables = new SceneSemantics.Tables();
    private int reconcileDepth;

    @Override
    public Key64 tableKey() {
        return NvSliderTables.Slider.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        if (SliderModel.hasVisualChildren(scene, nodeIndex, layout)) {
            return SUBTAG_CONTAINER;
        }
        final int row = scene.rowOf(table, nodeIndex);
        if (row >= 0 && table.bool(row, NvSliderTables.Slider.VERTICAL)) {
            return SUBTAG_SEEKBAR_VERTICAL;
        }
        return SUBTAG_SEEKBAR_HORIZONTAL;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return (view instanceof FrameLayout && !(view instanceof SliderHostView))
                ? (FrameLayout) view
                : null;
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
        return subtag != SUBTAG_CONTAINER;
    }

    @Override
    public boolean ownsNativePointer(View view, int subtag) {
        return subtag != SUBTAG_CONTAINER && view != null && view.isEnabled();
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
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final boolean vertical = LeafMeasure.rowBits(in.rowWords, NvSliderTables.Slider.VERTICAL, 0) != 0;
        final float insetX = LeafMeasure.clampNonNeg(in.paddingX) + LeafMeasure.clampNonNeg(in.borderWidth) * 2f;
        final float insetY = LeafMeasure.clampNonNeg(in.paddingY) + LeafMeasure.clampNonNeg(in.borderWidth) * 2f;
        final float baseW = vertical ? NvSliderPolicy.SLIDER_THICKNESS_PX : NvSliderPolicy.SLIDER_DEFAULT_LENGTH_PX;
        final float baseH = vertical ? NvSliderPolicy.SLIDER_DEFAULT_LENGTH_PX : NvSliderPolicy.SLIDER_THICKNESS_PX;
        final float cw = Math.max(0f, baseW - insetX);
        final float ch = Math.max(0f, baseH - insetY);
        final float thumbW = Math.max(0f, NvSliderPolicy.SLIDER_THUMB_DIAMETER_PX - insetX);
        final float thumbH = Math.max(0f, NvSliderPolicy.SLIDER_THUMB_DIAMETER_PX - insetY);
        float iw = cw;
        float ih = ch;
        if (!vertical) {
            if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_DEFINITE) {
                iw = Math.min(cw, LeafMeasure.clampNonNeg(in.availWidth));
            } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT) {
                iw = thumbW;
            }
        } else {
            if (in.availHeightKind == NvRuntimeAbi.AVAIL_SPACE_DEFINITE) {
                ih = Math.min(ch, LeafMeasure.clampNonNeg(in.availHeight));
            } else if (in.availHeightKind == NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT) {
                ih = thumbH;
            }
        }
        outWh[0] = LeafMeasure.hasKnown(in.knownWidth) ? LeafMeasure.clampNonNeg(in.knownWidth) : iw;
        outWh[1] = LeafMeasure.hasKnown(in.knownHeight) ? LeafMeasure.clampNonNeg(in.knownHeight) : ih;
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
        final SeekBar seekBar;
        final SliderHostView hostView;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            seekBar = null;
            hostView = null;
        } else if (subtag == SUBTAG_SEEKBAR_VERTICAL) {
            seekBar = new SeekBar(context);
            seekBar.setMax(SliderModel.PROGRESS_MAX);
            hostView = new SliderHostView(context, seekBar);
            view = hostView;
        } else {
            seekBar = new SeekBar(context);
            seekBar.setMax(SliderModel.PROGRESS_MAX);
            hostView = null;
            view = seekBar;
        }

        final NodeState state = new NodeState(view, seekBar, hostView, subtag, host, d);
        states.put(nodeId, state);

        final View focusTarget = seekBar != null ? seekBar : view;
        focusTarget.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled) {
                state.host.send(r -> r.focus(nodeId, nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, nowUs()));
            }
        });

        if (seekBar != null) {
            seekBar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override
                public void onProgressChanged(SeekBar sb, int progress, boolean fromUser) {
                    if (!fromUser || state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || isSubtreeDisabled(sb)) {
                        snapProgress(state, sb);
                        return;
                    }
                    final float val = SliderModel.progressToValue(progress, state.min, state.max, state.step);
                    state.lastUserValue = val;
                    state.hasUserValue = true;
                    final int genBefore = state.syncGeneration;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.CHANGE, val);
                    if (!state.trackingTouch) {
                        dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.COMMIT, val);
                        if (state.syncGeneration == genBefore && sb.getProgress() != state.lastProgress) {
                            snapProgress(state, sb);
                        }
                    }
                }

                @Override
                public void onStartTrackingTouch(SeekBar sb) {
                    if (state.effectiveDisabled || state.degenerateRange || isSubtreeDisabled(sb)) return;
                    state.trackingTouch = true;
                    state.lastUserValue =
                            SliderModel.progressToValue(sb.getProgress(), state.min, state.max, state.step);
                    state.hasUserValue = true;
                }

                @Override
                public void onStopTrackingTouch(SeekBar sb) {
                    state.trackingTouch = false;
                    if (state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || isSubtreeDisabled(sb)) {
                        snapProgress(state, sb);
                        return;
                    }
                    final float val = state.hasUserValue
                            ? state.lastUserValue
                            : SliderModel.progressToValue(sb.getProgress(), state.min, state.max, state.step);
                    final int genBefore = state.syncGeneration;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.COMMIT, val);
                    if (state.syncGeneration == genBefore && sb.getProgress() != state.lastProgress) {
                        snapProgress(state, sb);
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
            view.addOnLayoutChangeListener(state.layoutListener);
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
            if (view instanceof SeekBar) ((SeekBar) view).setOnSeekBarChangeListener(null);
            if (view instanceof SliderHostView) {
                final SeekBar inner = ((SliderHostView) view).seekBar();
                inner.setOnSeekBarChangeListener(null);
                inner.setOnFocusChangeListener(null);
            }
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
        st.syncGeneration++;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;

        tables.bind(scene);
        st.widthDp = Math.max(0f, SceneSemantics.finite(scene.width(nodeIndex), 0f));
        st.heightDp = Math.max(0f, SceneSemantics.finite(scene.height(nodeIndex), 0f));

        final float value = table.f32(row, NvSliderTables.Slider.VALUE);
        final float min = table.f32(row, NvSliderTables.Slider.MIN);
        final float max = table.f32(row, NvSliderTables.Slider.MAX);
        final float step = table.f32(row, NvSliderTables.Slider.STEP);
        final boolean disabled = table.bool(row, NvSliderTables.Slider.DISABLED);
        final boolean vertical = table.bool(row, NvSliderTables.Slider.VERTICAL);
        final String label = scene.text(table, row, NvSliderTables.Slider.LABEL);
        final boolean hasTint = table.isPresent(row, NvSliderTables.Slider.TINT);
        final int tintRgba = hasTint ? table.color(row, NvSliderTables.Slider.TINT) : 0;
        final boolean coreDisabled = SceneSemantics.disabled(scene, tables, nodeIndex);
        final boolean effectiveDisabled = disabled || coreDisabled;
        final float lo = SliderModel.normalizeMin(min, max);
        final float hi = SliderModel.normalizeMax(min, max);
        final boolean degenerateRange = hi <= lo;
        final boolean isRtl = scene.facts().layoutDirectionAt(nodeIndex) == NvRuntimeAbi.LAYOUT_DIR_RTL;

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
        st.min = min;
        st.max = max;
        st.step = step;
        st.effectiveDisabled = effectiveDisabled;
        st.degenerateRange = degenerateRange;
        final boolean enabled = !effectiveDisabled;
        final boolean interactive = enabled && !degenerateRange;
        if (view.isEnabled() != interactive) view.setEnabled(interactive);
        final View focusTarget = st.seekBar != null ? st.seekBar : view;
        applyFocusable(focusTarget, interactive && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || st.seekBar == null) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : SliderModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final SeekBar sb = st.seekBar;
        if (sb.isEnabled() != interactive) sb.setEnabled(interactive);
        if (sb.getMax() != SliderModel.PROGRESS_MAX) {
            sb.setMax(SliderModel.PROGRESS_MAX);
        }
        final int keyInc = SliderModel.keyProgressIncrement(min, max, step);
        if (sb.getKeyProgressIncrement() != keyInc) {
            sb.setKeyProgressIncrement(keyInc);
        }

        final int targetDir = vertical
                ? View.LAYOUT_DIRECTION_LTR
                : (isRtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
        if (st.lastLayoutDirection != targetDir) {
            sb.setLayoutDirection(targetDir);
            st.lastLayoutDirection = targetDir;
        }

        final float quantized = SliderModel.quantize(value, min, max, step);
        final int progress = SliderModel.valueToProgress(quantized, min, max);
        st.lastProgress = progress;
        st.lastUserValue = quantized;
        st.hasUserValue = false;
        st.syncing = true;
        try {
            if (sb.getProgress() != progress) {
                sb.setProgress(progress);
            }
        } finally {
            st.syncing = false;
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
            final CharSequence curDesc = view.getContentDescription();
            if (curDesc == null || st.appliedFallbackLabel) {
                if (curDesc == null || !label.contentEquals(curDesc)) {
                    view.setContentDescription(label);
                }
                st.appliedFallbackLabel = true;
            }
        } else if (st.appliedFallbackLabel) {
            view.setContentDescription(null);
            st.appliedFallbackLabel = false;
        }

        final int fillArgb = Rgba.toArgb(SliderModel.activeFillRgba(hasTint, tintRgba));
        final int trackArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : Rgba.toArgb((int) NvSliderPolicy.SLIDER_TRACK_RGBA);
        if (!st.tintStyled || st.lastFillArgb != fillArgb) {
            final ColorStateList fillList = ColorStateList.valueOf(fillArgb);
            sb.setProgressTintList(fillList);
            sb.setThumbTintList(fillList);
            st.lastFillArgb = fillArgb;
        }
        if (!st.tintStyled || st.lastTrackArgb != trackArgb) {
            sb.setProgressBackgroundTintList(ColorStateList.valueOf(trackArgb));
            st.lastTrackArgb = trackArgb;
        }
        st.tintStyled = true;

        final float alpha = hasExplicitOpacity
                ? visOpacity
                : (enabled ? 1f : SliderModel.DISABLED_OPACITY);
        if (view.getAlpha() != alpha) {
            view.setAlpha(alpha);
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
            if (view.getBackground() != bg) {
                view.setBackground(bg);
            }
            applyGeometryClamp(st);
        } else if (st.bgStyled) {
            view.setBackground(null);
            st.bgStyled = false;
            st.lastRadiusBits = -1;
        }
    }

    private static void dispatchSliderEvent(NodeState state, int nodeId, int eventId, float val) {
        if (state.host == null) return;
        final float canonical = val == 0f ? 0f : val;
        final int bits = Float.floatToRawIntBits(canonical);
        state.host.send(r -> r.tableEvent(
                NvSliderTables.Slider.KEY,
                eventId,
                nodeId,
                nowUs(),
                0,
                bits,
                0,
                0,
                0,
                0,
                0,
                null));
    }

    private static void snapProgress(NodeState state, SeekBar sb) {
        state.syncing = true;
        try {
            if (sb.getProgress() != state.lastProgress) {
                sb.setProgress(state.lastProgress);
            }
        } finally {
            state.syncing = false;
        }
    }

    private static void applyGeometryClamp(NodeState st) {
        if (st.seekBar == null || !st.bgStyled) return;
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

    private static float sanitizeDensity(float density) {
        return Float.isFinite(density) && density > 0f ? density : 1f;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000L;
    }

    private static final class NodeState {
        final View view;
        final SeekBar seekBar;
        final SliderHostView hostView;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        FrameHost host;
        float density;
        float widthDp;
        float heightDp;
        float resolvedRadiusDp;
        float min;
        float max = 100f;
        float step;
        boolean effectiveDisabled;
        boolean degenerateRange;
        boolean trackingTouch;
        boolean syncing;
        boolean appliedFallbackLabel;
        boolean hasUserValue;
        float lastUserValue;
        int lastProgress;
        int syncGeneration;
        boolean tintStyled;
        boolean bgStyled;
        int lastFillArgb;
        int lastTrackArgb;
        int lastBorderArgb;
        int lastStrokePx;
        int lastRadiusBits = -1;
        int lastLayoutDirection = -1;

        NodeState(
                View view,
                SeekBar seekBar,
                SliderHostView hostView,
                int subtag,
                FrameHost host,
                float density) {
            this.view = view;
            this.seekBar = seekBar;
            this.hostView = hostView;
            this.subtag = subtag;
            this.host = host;
            this.density = density;
        }

        void detach() {
            if (seekBar != null) {
                seekBar.setOnSeekBarChangeListener(null);
                seekBar.setOnFocusChangeListener(null);
            }
            if (hostView != null) {
                hostView.resetToHorizontal();
            }
            if (layoutListener != null) {
                view.removeOnLayoutChangeListener(layoutListener);
                layoutListener = null;
            }
            view.setOnClickListener(null);
            view.setOnFocusChangeListener(null);
        }
    }
}
