package io.github.nativeview.modules.glass;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.glass.generated.NvGlassTables;

/**
 * Android Views {@link NvAndroidNativeViewComponent} plugin for {@code nv.glass}.
 */
public final class NvGlassAndroidComponent implements NvAndroidNativeViewComponent {
    @Override
    public Key64 tableKey() {
        return NvGlassTables.Glass.KEY;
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
        final NvGlassSurfaceView view = new NvGlassSurfaceView(context);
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
        if (!(view instanceof NvGlassSurfaceView)) return;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        final TableReader visualTable = scene.findTable(NvTables.Visual.KEY);
        final int visualRow = visualTable != null ? scene.rowOf(visualTable, nodeIndex) : -1;
        final GlassProps props = GlassProps.decode(table, row, visualTable, visualRow);
        ((NvGlassSurfaceView) view).applyProps(props, density);
    }

    @Override
    public void unmount(View view, int nodeId) {
        if (view instanceof NvGlassSurfaceView) {
            ((NvGlassSurfaceView) view).detach();
        }
    }

    @Override
    public void clear() {}

    @Override
    public ViewGroup childContainer(View view) {
        if (view instanceof NvGlassSurfaceView) {
            return ((NvGlassSurfaceView) view).contentContainer();
        }
        return view instanceof ViewGroup ? (ViewGroup) view : null;
    }
}
