package io.github.nativeview.modules.slider;

import android.content.Context;
import android.content.res.ColorStateList;
import android.graphics.Color;
import android.graphics.drawable.GradientDrawable;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.SeekBar;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.android.NvControlViews;
import io.github.nativeview.android.NvStatefulViewComponent;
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


/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.slider}: mounts a
 * real {@link android.widget.SeekBar} (subtag {@code 0} horizontal, subtag {@code 2} vertical via
 * {@link SliderHostView}) mapped across {@code [min, max]} with step quantization, single-source
 * {@link NvSliderPolicy} tinting, RTL mirroring (horizontal only), keyboard/TalkBack {@code CHANGE}
 * + {@code COMMIT}, controlled snapback, and a child-hosting {@link FrameLayout} (subtag {@code 1})
 * when visual children exist.
 */
public final class NvSliderAndroidComponent extends NvStatefulViewComponent<NvSliderAndroidComponent.NodeState> {
    static final int SUBTAG_SEEKBAR_HORIZONTAL = 0;
    static final int SUBTAG_CONTAINER = 1;
    static final int SUBTAG_SEEKBAR_VERTICAL = 2;
    static final int SUBTAG_FLUID = 3;
    private static final int DARK_FLUID_CAPSULE_ARGB = Color.argb(0x38, 0xFF, 0xFF, 0xFF);

    @Override
    public Key64 tableKey() {
        return NvSliderTables.Slider.KEY;
    }

    @Override
    public int subtag(SceneReader scene, TableReader table, int nodeIndex) {
        final TableReader layout = scene.findTable(NvTables.Layout.KEY);
        if (SceneSemantics.hasVisualChildren(scene, nodeIndex, layout)) {
            return SUBTAG_CONTAINER;
        }
        final int row = scene.rowOf(table, nodeIndex);
        if (row >= 0) {
            if (table.u32(row, NvSliderTables.Slider.STYLE) == NvSliderTables.Values.SliderStyle.FLUID) {
                return SUBTAG_FLUID;
            }
            if (table.bool(row, NvSliderTables.Slider.VERTICAL)) {
                return SUBTAG_SEEKBAR_VERTICAL;
            }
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
    public View mount(
            Context context,
            int nodeId,
            int subtag,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        final float d = NvControlViews.sanitizeDensity(density);
        final View view;
        final SeekBar seekBar;
        final SliderHostView hostView;
        final FluidSliderView fluidView;
        if (subtag == SUBTAG_CONTAINER) {
            view = new FrameLayout(context);
            seekBar = null;
            hostView = null;
            fluidView = null;
        } else if (subtag == SUBTAG_FLUID) {
            fluidView = new FluidSliderView(context);
            seekBar = null;
            hostView = null;
            view = fluidView;
        } else if (subtag == SUBTAG_SEEKBAR_VERTICAL) {
            seekBar = new SeekBar(context);
            seekBar.setMax(SliderModel.PROGRESS_MAX);
            hostView = new SliderHostView(context, seekBar);
            fluidView = null;
            view = hostView;
        } else {
            seekBar = new SeekBar(context);
            seekBar.setMax(SliderModel.PROGRESS_MAX);
            hostView = null;
            fluidView = null;
            view = seekBar;
        }

        final NodeState state = new NodeState(view, seekBar, hostView, fluidView, subtag, host, d);
        track(nodeId, state);

        final View focusTarget = seekBar != null ? seekBar : view;
        focusTarget.setOnFocusChangeListener((v, hasFocus) -> {
            if (reconcileDepth != 0 || state.host == null) return;
            if (hasFocus && v.isEnabled() && !state.effectiveDisabled) {
                state.host.send(r -> r.focus(nodeId, NvControlViews.nowUs()));
            } else if (!hasFocus) {
                state.host.send(r -> r.blur(nodeId, NvControlViews.nowUs()));
            }
        });

        if (fluidView != null) {
            fluidView.setListener(new FluidSliderView.Listener() {
                @Override
                public void onValueChanged(float val) {
                    if (state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(fluidView)) {
                        return;
                    }
                    state.lastUserValue = val;
                    state.hasUserValue = true;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.CHANGE, val);
                }

                @Override
                public void onValueCommitted(float val) {
                    if (state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(fluidView)) {
                        fluidView.snapToControlledValue();
                        return;
                    }
                    final int genBefore = state.syncGeneration;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.COMMIT, val);
                    if (state.syncGeneration == genBefore) {
                        fluidView.snapToControlledValue();
                    }
                }

                @Override
                public void onStretchChanged(float stretchDp) {
                    if ((state.syncing || reconcileDepth != 0) && stretchDp != 0f) return;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.STRETCH, stretchDp);
                }

                @Override
                public void onAccessibilityStep(float targetValue) {
                    if (state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(fluidView)) {
                        return;
                    }
                    final int genBefore = state.syncGeneration;
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.CHANGE, targetValue);
                    dispatchSliderEvent(state, nodeId, NvSliderTables.Slider.Event.COMMIT, targetValue);
                    if (state.syncGeneration == genBefore) {
                        fluidView.snapToControlledValue();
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
        } else if (seekBar != null) {
            seekBar.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override
                public void onProgressChanged(SeekBar sb, int progress, boolean fromUser) {
                    if (!fromUser || state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(sb)) {
                        snapProgress(state, sb);
                        return;
                    }
                    final float val = SliderModel.progressToValue(
                            progress, state.min, state.max, state.step, state.tickCount, state.snapToTicks);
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
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(sb)) return;
                    state.trackingTouch = true;
                    state.lastUserValue = SliderModel.progressToValue(
                            sb.getProgress(), state.min, state.max, state.step, state.tickCount, state.snapToTicks);
                    state.hasUserValue = true;
                }

                @Override
                public void onStopTrackingTouch(SeekBar sb) {
                    state.trackingTouch = false;
                    if (state.syncing || reconcileDepth != 0) return;
                    if (state.effectiveDisabled || state.degenerateRange || NvControlViews.isSubtreeDisabled(sb)) {
                        snapProgress(state, sb);
                        return;
                    }
                    final float val = state.hasUserValue
                            ? state.lastUserValue
                            : SliderModel.progressToValue(
                                    sb.getProgress(),
                                    state.min,
                                    state.max,
                                    state.step,
                                    state.tickCount,
                                    state.snapToTicks);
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
    protected void detachUntracked(View view) {
        if (view instanceof SeekBar) ((SeekBar) view).setOnSeekBarChangeListener(null);
        if (view instanceof FluidSliderView) ((FluidSliderView) view).detach();
        if (view instanceof SliderHostView) {
            final SeekBar inner = ((SliderHostView) view).seekBar();
            inner.setOnSeekBarChangeListener(null);
            inner.setOnFocusChangeListener(null);
        }
        super.detachUntracked(view);
    }

    @Override
    protected void applyRow(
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

        final SliderModel model = SliderModel.decode(scene, table, nodeIndex);
        if (model == null) return;
        final float value = model.value();
        final float min = model.min();
        final float max = model.max();
        final float step = model.step();
        final boolean disabled = model.disabled();
        final boolean vertical = model.vertical();
        final String label = model.label();
        final boolean hasTint = model.hasTint();
        final int tintRgba = model.tintRgba();
        final boolean hasNeutralValue = model.hasNeutralValue();
        final float neutralValue = model.neutralValue();
        final int tickCount = model.tickCount();
        final boolean snapToTicks = model.snapToTicks();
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
        st.tickCount = tickCount;
        st.snapToTicks = snapToTicks;
        st.effectiveDisabled = effectiveDisabled;
        st.degenerateRange = degenerateRange;
        final boolean enabled = !effectiveDisabled;
        final boolean interactive = enabled && !degenerateRange;
        if (view.isEnabled() != interactive) view.setEnabled(interactive);
        final View focusTarget = st.seekBar != null ? st.seekBar : view;
        NvControlViews.applyFocusable(focusTarget, interactive && scene.facts().focusableAt(nodeIndex) != 0);

        if (st.subtag == SUBTAG_CONTAINER || (st.seekBar == null && st.fluidView == null)) {
            if (!hasExplicitOpacity) {
                final float containerAlpha = enabled ? 1f : SliderModel.DISABLED_OPACITY;
                if (view.getAlpha() != containerAlpha) view.setAlpha(containerAlpha);
            }
            return;
        }

        final float quantized = SliderModel.quantizeTicks(value, min, max, step, tickCount, snapToTicks);
        final int fillArgb = Rgba.toArgb(SliderModel.activeFillRgba(hasTint, tintRgba));
        final boolean dark = NvControlViews.isDark(scene, tables, nodeIndex, view.getContext());
        final int trackArgb = Rgba.a(visBg) > 0
                ? Rgba.toArgb(visBg)
                : (st.fluidView != null && dark
                        ? DARK_FLUID_CAPSULE_ARGB
                        : Rgba.toArgb((int) NvSliderPolicy.SLIDER_TRACK_RGBA));

        if (st.fluidView != null) {
            st.lastUserValue = quantized;
            st.hasUserValue = false;
            st.fluidView.update(
                    density,
                    quantized,
                    min,
                    max,
                    step,
                    vertical,
                    isRtl,
                    hasNeutralValue,
                    neutralValue,
                    tickCount,
                    snapToTicks,
                    interactive,
                    degenerateRange,
                    fillArgb,
                    trackArgb,
                    dark);
        } else {
            final SeekBar sb = st.seekBar;
            if (sb.isEnabled() != interactive) sb.setEnabled(interactive);
            if (sb.getMax() != SliderModel.PROGRESS_MAX) {
                sb.setMax(SliderModel.PROGRESS_MAX);
            }
            final int keyInc = SliderModel.keyProgressIncrement(min, max, step, tickCount, snapToTicks);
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
            st.invalidateRadius();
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
                NvControlViews.nowUs(),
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
        if ((st.seekBar == null && st.fluidView == null) || !st.bgStyled) return;
        st.applyClampedRadius(st.background);
    }

    static final class NodeState extends NvStatefulViewComponent.NodeState {
        final SeekBar seekBar;
        final SliderHostView hostView;
        final FluidSliderView fluidView;
        final int subtag;
        final GradientDrawable background = new GradientDrawable();
        View.OnLayoutChangeListener layoutListener;
        float min;
        float max = 100f;
        float step;
        int tickCount;
        boolean snapToTicks;
        boolean degenerateRange;
        boolean trackingTouch;
        boolean syncing;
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
        int lastLayoutDirection = -1;

        NodeState(
                View view,
                SeekBar seekBar,
                SliderHostView hostView,
                FluidSliderView fluidView,
                int subtag,
                FrameHost host,
                float density) {
            super(view, host, density);
            this.seekBar = seekBar;
            this.hostView = hostView;
            this.fluidView = fluidView;
            this.subtag = subtag;
        }

        @Override
        public void detach() {
            if (seekBar != null) {
                seekBar.setOnSeekBarChangeListener(null);
                seekBar.setOnFocusChangeListener(null);
            }
            if (fluidView != null) {
                fluidView.detach();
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
