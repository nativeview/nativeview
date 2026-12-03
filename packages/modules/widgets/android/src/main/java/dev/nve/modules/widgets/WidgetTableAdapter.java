package dev.nve.modules.widgets;

import android.app.PendingIntent;
import android.content.Context;
import android.os.Build;
import android.widget.RemoteViews;
import dev.nve.host.FieldSpec;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.datetext.generated.NveDateTextTables;
import dev.nve.modules.gauge.generated.NveGaugeTables;
import dev.nve.modules.progress.generated.NveProgressTables;
import dev.nve.modules.svg.generated.NveSvgTables;
import dev.nve.modules.toggle.generated.NveToggleTables;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.datetext.DateTextModel;
import dev.nve.modules.datetext.DateTextRemoteViews;
import dev.nve.modules.gauge.GaugeModel;
import dev.nve.modules.gauge.GaugeRemoteViews;
import dev.nve.modules.progress.ProgressModel;
import dev.nve.modules.progress.ProgressRemoteViews;
import dev.nve.modules.svg.SvgModel;
import dev.nve.modules.svg.SvgRemoteViews;
import dev.nve.modules.toggle.ToggleModel;
import dev.nve.modules.toggle.ToggleRemoteViews;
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

        map.put(NveSvgTables.Svg.KEY.value(), (ctx, reader, table, node) -> {
            final SvgModel model = SvgModel.decode(
                    reader, table, node, ctx.resources()::fetch, SvgModel.MAX_SVG_OP_BYTES);
            if (model == null) return null;
            final int wPx = ctx.layoutDimPx(node, NveTables.Layout.WIDTH, 24f);
            final int hPx = ctx.layoutDimPx(node, NveTables.Layout.HEIGHT, 24f);
            final RemoteViews rv = SvgRemoteViews.build(
                    ctx.context(), model, wPx, hPx, ctx.isRtl(), ctx.accessibilityLabel(node));
            return rv == null ? null : new AdaptedView(rv, dev.nve.modules.svg.R.id.nve_w_svg_image, 0, false);
        });

        map.put(NveGaugeTables.Gauge.KEY.value(), (ctx, reader, table, node) -> {
            final GaugeModel model = GaugeModel.decode(reader, table, node);
            if (model == null) return null;
            final int sizePx = ctx.layoutDimPx(node, NveTables.Layout.WIDTH, 48f);
            final RemoteViews rv = GaugeRemoteViews.build(ctx.context(), model, sizePx);
            if (rv == null) return null;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, dev.nve.modules.gauge.R.id.nve_w_gauge_label, fg);
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, dev.nve.modules.gauge.R.id.nve_w_gauge_value, fg);
            }
            final int rootId = rv.getLayoutId() == dev.nve.modules.gauge.R.layout.nve_w_gauge_circular
                    ? dev.nve.modules.gauge.R.id.nve_w_gauge_circular_root
                    : dev.nve.modules.gauge.R.id.nve_w_gauge_linear_root;
            return new AdaptedView(rv, rootId, 2, false);
        });

        map.put(NveProgressTables.Progress.KEY.value(), (ctx, reader, table, node) -> {
            final ProgressModel model = ProgressModel.decode(reader, table, node);
            if (model == null) return null;
            final RemoteViews rv = ProgressRemoteViews.build(ctx.context(), model, ctx.effectiveEpochS());
            return rv == null ? null : new AdaptedView(rv, dev.nve.modules.progress.R.id.nve_w_progress_bar, 0, false);
        });

        map.put(NveDateTextTables.DateText.KEY.value(), (ctx, reader, table, node) -> {
            final DateTextModel model = DateTextModel.decode(reader, table, node);
            if (model == null) return null;
            final RemoteViews rv = DateTextRemoteViews.build(
                    ctx.context(), model, ctx.nowWallMs(), ctx.nowElapsedMs(), false, 0);
            if (rv == null) return null;
            final int rootId = rv.getLayoutId() == dev.nve.modules.datetext.R.layout.nve_w_date_chronometer
                    ? dev.nve.modules.datetext.R.id.nve_w_date_chronometer
                    : dev.nve.modules.datetext.R.id.nve_w_date_text;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(ctx.context(), rv, rootId, fg);
            }
            return new AdaptedView(rv, rootId, 0, false);
        });

        map.put(NveToggleTables.Toggle.KEY.value(), (ctx, reader, table, node) -> {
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
                            ctx.context(), rv, dev.nve.modules.toggle.R.id.nve_w_toggle_switch, fg);
                }
                return new AdaptedView(rv, dev.nve.modules.toggle.R.id.nve_w_toggle_switch, 0, true);
            }
            if (fg.hasColor()) {
                WidgetAdaptiveColors.applyTextColor(
                        ctx.context(), rv, dev.nve.modules.toggle.R.id.nve_w_toggle_label, fg);
                WidgetAdaptiveColors.applyTextColor(
                        ctx.context(), rv, dev.nve.modules.toggle.R.id.nve_w_toggle_state, fg);
            }
            return new AdaptedView(rv, dev.nve.modules.toggle.R.id.nve_w_toggle_compat_root, 1, true);
        });

        return Collections.unmodifiableMap(map);
    }
}
