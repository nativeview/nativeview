package dev.nve.modules.gauge;

import android.graphics.Canvas;
import dev.nve.android.NveAndroidPaintComponent;
import dev.nve.android.NvePaintLayer;
import dev.nve.android.TablePaintCache;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.SceneSemantics;
import dev.nve.host.TableReader;
import dev.nve.host.generated.NveTables;
import dev.nve.modules.gauge.generated.NveGaugeTables;
import java.util.Objects;
import java.util.function.IntConsumer;

/**
 * Pluggable Android Views {@link NveAndroidPaintComponent} for {@code nve.gauge}: prepares
 * {@code nve.gauge} rows table-major (with inherited {@code Typography} color fallback) and paints
 * circular/linear gauges via {@link GaugeCanvasPainter} inside {@code NveAndroidPaintView}.
 */
public final class NveGaugeAndroidComponent implements NveAndroidPaintComponent {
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
        return NveGaugeTables.Gauge.KEY;
    }

    @Override
    public NvePaintLayer paintLayer() {
        return NvePaintLayer.BEFORE_BORDERS;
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
        currentTypo = scene.findTable(NveTables.Typography.KEY);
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
                table.f32(row, NveGaugeTables.Gauge.VALUE),
                table.f32(row, NveGaugeTables.Gauge.MIN),
                table.f32(row, NveGaugeTables.Gauge.MAX));
        final boolean circular = GaugeModel.Style.fromWire(table.u32(row, NveGaugeTables.Gauge.STYLE)).isCircular();
        final String valueText = scene.text(table, row, NveGaugeTables.Gauge.VALUE_TEXT);
        final boolean hasTint = table.isPresent(row, NveGaugeTables.Gauge.TINT);
        final int tintRgba = hasTint ? table.color(row, NveGaugeTables.Gauge.TINT) : 0;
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
