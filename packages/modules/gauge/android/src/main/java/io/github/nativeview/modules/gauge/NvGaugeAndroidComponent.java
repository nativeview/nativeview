package io.github.nativeview.modules.gauge;

import android.graphics.Canvas;
import io.github.nativeview.android.NvAndroidPaintComponent;
import io.github.nativeview.android.NvPaintLayer;
import io.github.nativeview.android.TablePaintCache;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.gauge.generated.NvGaugeTables;
import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NvAndroidPaintComponent} for {@code nv.gauge}: prepares
 * {@code nv.gauge} rows table-major (with inherited {@code Typography} color fallback) and paints
 * circular/linear gauges via {@link GaugeCanvasPainter} inside {@code NvAndroidPaintView}.
 */
public final class NvGaugeAndroidComponent implements NvAndroidPaintComponent {
    private static final class Entry extends TablePaintCache.Entry {
        float fraction;
        boolean circular;
        String valueText = "";
        boolean hasTint;
        int tintRgba;
        int inheritedColorRgba;
    }

    private final GaugeCanvasPainter painter = new GaugeCanvasPainter();
    private final TablePaintCache<Entry> cache = new TablePaintCache<>(Entry::new, this::bindRow, true, false);
    private TableReader currentTypo;

    @Override
    public Key64 tableKey() {
        return NvGaugeTables.Gauge.KEY;
    }

    @Override
    public NvPaintLayer paintLayer() {
        return NvPaintLayer.BEFORE_BORDERS;
    }

    @Override
    public void clear() {
        cache.clear();
    }

    @Override
    public void prepareBatch(
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density,
            boolean fullSync,
            IntConsumer invalidateNode) {
        currentTypo = scene.findTable(NvTables.Typography.KEY);
        try {
            cache.prepareBatch(scene, table, fullSync, invalidateNode);
        } finally {
            currentTypo = null;
        }
    }

    private boolean bindRow(
            Entry entry,
            int nodeId,
            TableReader table,
            int row,
            SceneReader scene,
            int nodeIndex,
            boolean force) {
        final float frac = GaugeModel.normalize(
                table.f32(row, NvGaugeTables.Gauge.VALUE),
                table.f32(row, NvGaugeTables.Gauge.MIN),
                table.f32(row, NvGaugeTables.Gauge.MAX));
        final boolean circular = GaugeModel.Style.fromWire(table.u32(row, NvGaugeTables.Gauge.STYLE)).isCircular();
        final String valueText = scene.text(table, row, NvGaugeTables.Gauge.VALUE_TEXT);
        final boolean hasTint = table.isPresent(row, NvGaugeTables.Gauge.TINT);
        final int tintRgba = hasTint ? table.color(row, NvGaugeTables.Gauge.TINT) : 0;
        final int inheritedColor = SceneSemantics.resolveInheritedColor(scene, currentTypo, nodeIndex);

        final boolean changed = force
                || Float.floatToRawIntBits(entry.fraction) != Float.floatToRawIntBits(frac)
                || entry.circular != circular
                || !Objects.equals(entry.valueText, valueText)
                || entry.hasTint != hasTint
                || (hasTint && entry.tintRgba != tintRgba)
                || entry.inheritedColorRgba != inheritedColor;
        if (changed) {
            entry.fraction = frac;
            entry.circular = circular;
            entry.valueText = valueText;
            entry.hasTint = hasTint;
            entry.tintRgba = tintRgba;
            entry.inheritedColorRgba = inheritedColor;
        }
        return changed;
    }

    @Override
    public void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density) {
        final Entry entry = cache.get(nodeId);
        if (entry == null) return;
        painter.draw(
                canvas,
                widthPx,
                heightPx,
                density,
                entry.fraction,
                entry.circular,
                entry.valueText,
                entry.hasTint,
                entry.tintRgba,
                entry.inheritedColorRgba);
    }
}
