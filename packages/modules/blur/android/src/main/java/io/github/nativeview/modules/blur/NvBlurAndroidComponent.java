package io.github.nativeview.modules.blur;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;
import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.blur.generated.NvBlurTables;
import java.util.HashMap;
import java.util.Map;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.blur_surface}:
 * mounts {@link NvBlurSurfaceView} with API 31+ {@code RenderEffect.createBlurEffect},
 * API &lt; 31 translucent tint fallback, circular and G2 continuous corner clipping, unblurred
 * child container hosting, and leak-free detach/clear.
 */
public final class NvBlurAndroidComponent implements NvAndroidNativeViewComponent {
    private final Map<Integer, NvBlurSurfaceView> mounted = new HashMap<>();

    @Override
    public Key64 tableKey() {
        return NvBlurTables.BlurSurface.KEY;
    }

    @Override
    public ViewGroup childContainer(View view) {
        return view instanceof NvBlurSurfaceView ? ((NvBlurSurfaceView) view).contentContainer() : null;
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
        final NvBlurSurfaceView view = new NvBlurSurfaceView(context);
        mounted.put(nodeId, view);
        sync(view, nodeId, scene, table, host, density, true);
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
        if (!(view instanceof NvBlurSurfaceView)) return;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex < 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        final BlurProps props = BlurProps.read(scene, table, nodeIndex, row);
        ((NvBlurSurfaceView) view).applyProps(props, density);
    }

    @Override
    public void unmount(View view, int nodeId) {
        final NvBlurSurfaceView tracked = mounted.remove(nodeId);
        if (view instanceof NvBlurSurfaceView) {
            ((NvBlurSurfaceView) view).detach();
        } else if (tracked != null) {
            tracked.detach();
        }
    }

    @Override
    public void clear() {
        for (NvBlurSurfaceView v : mounted.values()) {
            v.detach();
        }
        mounted.clear();
    }

    /** Number of currently mounted blur surface views (for lifecycle/leak assertions). */
    public int mountedCount() {
        return mounted.size();
    }
}
