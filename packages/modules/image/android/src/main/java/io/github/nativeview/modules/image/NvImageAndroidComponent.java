package io.github.nativeview.modules.image;

import android.content.Context;
import android.view.View;
import android.widget.ImageView;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.image.generated.NvImageTables;

/**
 * Pluggable Android Views {@link NvAndroidNativeViewComponent} for {@code nv.image}: mounts
 * native {@link ImageView}s driven by generated {@link NvImageTables} and
 * {@link io.github.nativeview.mediafit.generated.NvMediaFitValues}, backed by the shared
 * {@link NvBitmapCache}.
 */
public final class NvImageAndroidComponent implements NvAndroidNativeViewComponent {
    private final NvBitmapCache cache;
    private NvResourceViews resources;
    private Runnable unregisterCallbacks;

    public NvImageAndroidComponent() {
        this(NvBitmapCache.shared());
    }

    public NvImageAndroidComponent(NvBitmapCache cache) {
        this.cache = cache != null ? cache : NvBitmapCache.shared();
    }

    @Override
    public Key64 tableKey() {
        return NvImageTables.Image.KEY;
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
        final ImageView view = new ImageView(context);
        ensureResources(context).mount(nodeId, view, scene, table, host, density);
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
        if (view instanceof ImageView) {
            ensureResources(view.getContext()).sync(nodeId, (ImageView) view, scene, table, host, density, full);
        }
    }

    @Override
    public void onDirtyResource(
            int resourceId,
            SceneReader scene,
            TableReader table,
            FrameHost host,
            float density) {
        if (resources != null) {
            resources.rebind(scene, table, host, resourceId, density);
        }
    }

    @Override
    public void unmount(View view, int nodeId) {
        if (resources != null) {
            resources.unbind(nodeId);
        }
    }

    @Override
    public void clear() {
        if (resources != null) {
            resources.clear();
            resources = null;
        }
        if (unregisterCallbacks != null) {
            final Runnable r = unregisterCallbacks;
            unregisterCallbacks = null;
            r.run();
        }
    }

    @Override
    public void onMemoryPressure(int level) {
        cache.trimMemory(level);
    }

    private NvResourceViews ensureResources(Context context) {
        if (resources == null) {
            resources = new NvResourceViews(context, cache);
            if (context != null) {
                unregisterCallbacks = cache.registerComponentCallbacks(context);
            }
        }
        return resources;
    }
}
