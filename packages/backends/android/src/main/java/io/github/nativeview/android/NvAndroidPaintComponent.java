package io.github.nativeview.android;

import android.graphics.Canvas;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;

import java.util.function.IntConsumer;

/**
 * Table-major custom-paint component hosted inside a shared, container-capable
 * {@link NvAndroidPaintView}.
 *
 * <p>Instances live inside capability modules (e.g. {@code packages/modules/svg/android},
 * {@code packages/modules/canvas/android}) and are registered into
 * {@link NvAndroidComponentRegistry} without editing {@code packages/backends/android}.
 */
public interface NvAndroidPaintComponent extends NvAndroidComponent {
    /** Which layer this component paints in (default {@link NvPaintLayer#BEFORE_BORDERS}). */
    default NvPaintLayer paintLayer() { return NvPaintLayer.BEFORE_BORDERS; }

    /** Table-major frame preparation invoked once per frame while this component's table is active. */
    void prepareBatch(SceneReader scene, TableReader table, FrameHost host, float density, boolean fullSync, IntConsumer invalidateNode);

    /** Paints {@code nodeId} into {@code canvas} at {@code (widthPx, heightPx)} and {@code density}. */
    void paint(int nodeId, Canvas canvas, int widthPx, int heightPx, float density);
}
