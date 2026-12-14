package io.github.nativeview.modules.widgets;

import android.app.PendingIntent;
import android.content.Context;
import android.os.Build;
import android.util.TypedValue;
import android.widget.RemoteViews;
import io.github.nativeview.host.FieldSpec;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.datetext.generated.NvDateTextTables;
import io.github.nativeview.modules.gauge.generated.NvGaugeTables;
import io.github.nativeview.modules.progress.generated.NvProgressTables;
import io.github.nativeview.modules.svg.generated.NvSvgTables;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.datetext.DateTextModel;
import io.github.nativeview.modules.datetext.DateTextRemoteViews;
import io.github.nativeview.modules.gauge.GaugeModel;
import io.github.nativeview.modules.gauge.GaugeRemoteViews;
import io.github.nativeview.modules.progress.ProgressModel;
import io.github.nativeview.modules.progress.ProgressRemoteViews;
import io.github.nativeview.modules.svg.SvgModel;
import io.github.nativeview.modules.svg.SvgRemoteViews;
import io.github.nativeview.modules.toggle.ToggleModel;
import io.github.nativeview.modules.toggle.ToggleRemoteViews;
import java.util.Collections;
import java.util.HashMap;
import java.util.Map;
import java.util.Objects;

/**
 * Zero-lock module-owned leaf adapter interface and default adapter factory wiring the 5 standalone
 * Slice 4A Android RemoteViews leaves ({@code svg}, {@code gauge}, {@code progress},
 * {@code date-text}, {@code toggle}) without any circular dependency onto {@code widgets}.
 */
@FunctionalInterface
public interface WidgetTableAdapter {

    /** Lowered adapted leaf together with its root view id, internal ViewGroup depth, and action ownership. */
    final class AdaptedView {
        public final RemoteViews remoteViews;
        public final int rootViewId;
        public final int internalDepth;
        public final boolean handlesOwnAction;

        public AdaptedView(RemoteViews remoteViews, int rootViewId, int internalDepth, boolean handlesOwnAction) {
            this.remoteViews = Objects.requireNonNull(remoteViews, "remoteViews");
            this.rootViewId = rootViewId;
            this.internalDepth = Math.max(0, internalDepth);
            this.handlesOwnAction = handlesOwnAction;
        }
    }

    /** Lowers {@code nodeIndex} using its matched module table into an {@link AdaptedView}, or {@code null}. */
    AdaptedView lower(LowerContext ctx, SceneReader reader, TableReader table, int nodeIndex);

    /** Read-only lowering context passed to registered {@link WidgetTableAdapter}s. */
    interface LowerContext {
        Context context();

        int appWidgetId();

        long effectiveEpochS();

        long nowWallMs();

        long nowElapsedMs();

        float density();

        boolean isRtl();

        boolean isDeviceLocked();

        WidgetTypes.WidgetResourceLookup resources();

        WidgetAdaptiveColors.ResolvedColor resolveTextColor(int nodeIndex);

        default float resolveFontSizeSp(int nodeIndex) {
            return 0f;
        }

        int layoutDimPx(int nodeIndex, FieldSpec field, float defaultDp);

        String accessibilityLabel(int nodeIndex);

        PendingIntent buildActionPendingIntent(int nodeIndex, boolean isCompoundButton, Boolean toggleTargetValue);
    }

    /**
     * Returns an immutable default map registering the 5 built-in capability leaves keyed by
     * {@code Key64.value()}.
     */
    static Map<Long, WidgetTableAdapter> defaultAdapters() {
        final Map<Long, WidgetTableAdapter> map = new HashMap<>(8);

        map.put(NvSvgTables.Svg.KEY.value(), (ctx, reader, table, node) -> {
            final SvgModel model = SvgModel.decode(
                    reader, table, node, ctx.resources()::fetch, SvgModel.MAX_SVG_OP_BYTES);
            if (model == null) return null;
            final int wPx = ctx.layoutDimPx(node, NvTables.Layout.WIDTH, 24f);
            final int hPx = ctx.layoutDimPx(node, NvTables.Layout.HEIGHT, 24f);
            final RemoteViews rv = SvgRemoteViews.build(
                    ctx.context(), model, wPx, hPx, ctx.isRtl(), ctx.accessibilityLabel(node));
            return rv == null ? null : new AdaptedView(rv, io.github.nativeview.modules.svg.R.id.nv_w_svg_image, 0, false);
        });

        map.put(NvGaugeTables.Gauge.KEY.value(), (ctx, reader, table, node) -> {
            final GaugeModel model = GaugeModel.decode(reader, table, node);
            if (model == null) return null;
            final int sizePx = ctx.layoutDimPx(node, NvTables.Layout.WIDTH, 48f);
            final RemoteViews rv = GaugeRemoteViews.build(ctx.context(), model, sizePx);
            if (rv == null) return null;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, io.github.nativeview.modules.gauge.R.id.nv_w_gauge_label, fg);
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, io.github.nativeview.modules.gauge.R.id.nv_w_gauge_value, fg);
            }
            final int rootId = rv.getLayoutId() == io.github.nativeview.modules.gauge.R.layout.nv_w_gauge_circular
                    ? io.github.nativeview.modules.gauge.R.id.nv_w_gauge_circular_root
                    : io.github.nativeview.modules.gauge.R.id.nv_w_gauge_linear_root;
            return new AdaptedView(rv, rootId, 2, false);
        });

        map.put(NvProgressTables.Progress.KEY.value(), (ctx, reader, table, node) -> {
            final ProgressModel model = ProgressModel.decode(reader, table, node);
            if (model == null) return null;
            final RemoteViews rv = ProgressRemoteViews.build(ctx.context(), model, ctx.effectiveEpochS());
            return rv == null ? null : new AdaptedView(rv, io.github.nativeview.modules.progress.R.id.nv_w_progress_bar, 0, false);
        });

        map.put(NvDateTextTables.DateText.KEY.value(), (ctx, reader, table, node) -> {
            final DateTextModel model = DateTextModel.decode(reader, table, node);
            if (model == null) return null;
            final RemoteViews rv = DateTextRemoteViews.build(
                    ctx.context(), model, ctx.nowWallMs(), ctx.nowElapsedMs(), false, 0);
            if (rv == null) return null;
            final int rootId = rv.getLayoutId() == io.github.nativeview.modules.datetext.R.layout.nv_w_date_chronometer
                    ? io.github.nativeview.modules.datetext.R.id.nv_w_date_chronometer
                    : io.github.nativeview.modules.datetext.R.id.nv_w_date_text;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, rootId, fg);
            }
            final float fontSizeSp = ctx.resolveFontSizeSp(node);
            if (Float.isFinite(fontSizeSp) && fontSizeSp > 0f) {
                rv.setTextViewTextSize(rootId, TypedValue.COMPLEX_UNIT_SP, fontSizeSp);
            }
            return new AdaptedView(rv, rootId, 0, false);
        });

        map.put(NvToggleTables.Toggle.KEY.value(), (ctx, reader, table, node) -> {
            final ToggleModel model = ToggleModel.decode(reader, table, node);
            if (model == null) return null;
            final boolean isCompoundButton = Build.VERSION.SDK_INT >= 31;
            final PendingIntent pi = model.disabled()
                    ? null
                    : ctx.buildActionPendingIntent(node, isCompoundButton, model.toggledTargetValue());
            final RemoteViews rv = ToggleRemoteViews.build(ctx.context(), model, pi);
            if (rv == null) return null;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            if (isCompoundButton) {
                if (fg.hasColor()) {
                    WidgetAdaptiveColors.applyTextColor(
                            ctx.context(), rv, io.github.nativeview.modules.toggle.R.id.nv_w_toggle_switch, fg);
                }
                return new AdaptedView(rv, io.github.nativeview.modules.toggle.R.id.nv_w_toggle_switch, 0, true);
            }
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(
                        ctx.context(), rv, io.github.nativeview.modules.toggle.R.id.nv_w_toggle_label, fg);
                WidgetAdaptiveColors.applyTextColor(
                        ctx.context(), rv, io.github.nativeview.modules.toggle.R.id.nv_w_toggle_state, fg);
            }
            return new AdaptedView(rv, io.github.nativeview.modules.toggle.R.id.nv_w_toggle_compat_root, 1, true);
        });

        return Collections.unmodifiableMap(map);
    }
}
