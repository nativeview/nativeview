package dev.nve.modules.widgets;

import android.app.PendingIntent;
import android.content.Context;
import android.os.Build;
import android.widget.RemoteViews;
import dev.nve.host.Length;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveModuleTables;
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

/**
 * Zero-lock module-owned leaf adapter interface and default adapter factory wiring the 5 standalone
 * Slice 4A Android RemoteViews leaves ({@code svg}, {@code gauge}, {@code progress},
 * {@code date-text}, {@code toggle}) without any circular dependency onto {@code widgets}.
 */
@FunctionalInterface
public interface WidgetTableAdapter {

    /** Lowers {@code nodeIndex} using its matched module table into a standalone {@link RemoteViews}, or {@code null}. */
    RemoteViews lower(LowerContext ctx, SceneReader reader, TableReader table, int nodeIndex);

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

        PendingIntent buildActionPendingIntent(int nodeIndex, boolean isCompoundButton, Boolean toggleTargetValue);
    }

    /**
     * Returns an immutable default map registering the 5 built-in capability leaves keyed by
     * {@code Key64.value()}.
     */
    static Map<Long, WidgetTableAdapter> defaultAdapters() {
        final Map<Long, WidgetTableAdapter> map = new HashMap<>(8);

        map.put(NveModuleTables.Svg.KEY.value(), (ctx, reader, table, node) -> {
            final SvgModel model = SvgModel.decode(
                    reader, table, node, ctx.resources()::fetch, SvgModel.MAX_SVG_OP_BYTES);
            if (model == null) return null;
            final int wPx = resolveLayoutDimPx(reader, node, NveTables.Layout.WIDTH, 24f, ctx.density());
            final int hPx = resolveLayoutDimPx(reader, node, NveTables.Layout.HEIGHT, 24f, ctx.density());
            final String desc = resolveAccessibilityLabel(reader, node);
            return SvgRemoteViews.build(ctx.context(), model, wPx, hPx, ctx.isRtl(), desc);
        });

        map.put(NveModuleTables.Gauge.KEY.value(), (ctx, reader, table, node) -> {
            final GaugeModel model = GaugeModel.decode(reader, table, node);
            if (model == null) return null;
            final int sizePx = resolveLayoutDimPx(reader, node, NveTables.Layout.WIDTH, 48f, ctx.density());
            return GaugeRemoteViews.build(ctx.context(), model, sizePx);
        });

        map.put(NveModuleTables.Progress.KEY.value(), (ctx, reader, table, node) -> {
            final ProgressModel model = ProgressModel.decode(reader, table, node);
            if (model == null) return null;
            return ProgressRemoteViews.build(ctx.context(), model, ctx.effectiveEpochS());
        });

        map.put(NveModuleTables.DateText.KEY.value(), (ctx, reader, table, node) -> {
            final DateTextModel model = DateTextModel.decode(reader, table, node);
            if (model == null) return null;
            final WidgetAdaptiveColors.ResolvedColor fg = ctx.resolveTextColor(node);
            final boolean hasColor = fg.hasColor();
            final int argb = hasColor ? fg.argbFor(WidgetAdaptiveColors.isNightMode(ctx.context())) : 0;
            return DateTextRemoteViews.build(
                    ctx.context(), model, ctx.nowWallMs(), ctx.nowElapsedMs(), hasColor, argb);
        });

        map.put(NveModuleTables.Toggle.KEY.value(), (ctx, reader, table, node) -> {
            final ToggleModel model = ToggleModel.decode(reader, table, node);
            if (model == null) return null;
            final boolean isCompoundButton = Build.VERSION.SDK_INT >= 31;
            final PendingIntent pi = model.disabled()
                    ? null
                    : ctx.buildActionPendingIntent(node, isCompoundButton, model.toggledTargetValue());
            return ToggleRemoteViews.build(ctx.context(), model, pi);
        });

        return Collections.unmodifiableMap(map);
    }

    static int resolveLayoutDimPx(
            SceneReader reader, int node, dev.nve.host.FieldSpec field, float defaultDp, float density) {
        final TableReader layout = reader.findTable(NveTables.Layout.KEY);
        float dp = defaultDp;
        if (layout != null) {
            final int row = reader.rowOf(layout, node);
            if (row >= 0) {
                final int word = layout.u32(row, field);
                if (Length.unit(word) == Length.POINTS) {
                    final float v = Length.value(word);
                    if (Float.isFinite(v) && v > 0f) {
                        dp = v;
                    }
                }
            }
        }
        return Math.max(1, Math.round(dp * Math.max(density, 0.5f)));
    }

    static String resolveAccessibilityLabel(SceneReader reader, int node) {
        final TableReader a11y = reader.findTable(NveTables.Accessibility.KEY);
        if (a11y == null) return null;
        final int row = reader.rowOf(a11y, node);
        if (row < 0) return null;
        final String label = reader.text(a11y, row, NveTables.Accessibility.LABEL);
        return label.isEmpty() ? null : label;
    }
}
