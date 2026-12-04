package dev.nve.modules.image;

import android.content.Context;
import android.view.View;
import android.widget.ImageView;

import dev.nve.android.NveAndroidNativeViewComponent;
import dev.nve.host.FrameHost;
import dev.nve.host.Key64;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;
import dev.nve.modules.image.generated.NveImageTables;

/**
 * Pluggable Android Views {@link NveAndroidNativeViewComponent} for {@code nve.image}: mounts
 * native {@link ImageView}s driven by generated {@link NveImageTables} and
 * {@link dev.nve.mediafit.generated.NveMediaFitValues}, backed by the shared
 * {@link NveBitmapCache}.
 */
public final class NveImageAndroidComponent implements NveAndroidNativeViewComponent {
    private final NveBitmapCache cache;
    private NveResourceViews resources;
    private Runnable unregisterCallbacks;

    public NveImageAndroidComponent() {
        this(NveBitmapCache.shared());
    }

    public NveImageAndroidComponent(NveBitmapCache cache) {
        this.cache = cache != null ? cache : NveBitmapCache.shared();
    }

    @Override
    public Key64 tableKey() {
        return NveImageTables.Image.KEY;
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

    private NveResourceViews ensureResources(Context context) {
        if (resources == null) {
            resources = new NveResourceViews(context, cache);
            if (context != null) {
                unregisterCallbacks = cache.registerComponentCallbacks(context);
            }
        }
        return resources;
    }
}
