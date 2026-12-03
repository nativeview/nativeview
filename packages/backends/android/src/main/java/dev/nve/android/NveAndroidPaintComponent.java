package dev.nve.android;

import android.graphics.Canvas;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;

import java.util.function.IntConsumer;

/**
 * Table-major custom-paint component hosted inside a shared, container-capable
 * {@link NveAndroidPaintView}.
 *
 * <p>Instances live inside capability modules (e.g. {@code packages/modules/svg/android},
 * {@code packages/modules/canvas/android}) and are registered into
 * {@link NveAndroidComponentRegistry} without editing {@code packages/backends/android}.
 */
public interface NveAndroidPaintComponent extends NveAndroidComponent {
    /** Which layer this component paints in (default {@link NvePaintLayer#BEFORE_BORDERS}). */
    default NvePaintLayer paintLayer() { return NvePaintLayer.BEFORE_BORDERS; }

    /** Table-major frame preparation invoked once per frame while this component's table is active. */
    void prepareBatch(SceneReader scene, TableReader table, FrameHost host, float density, boolean fullSync, IntConsumer invalidateNode);

    /** Paints {@code nodeId} into {@code canvas} at {@code (widthPx, heightPx)} and {@code density}. */
    void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density);
}
