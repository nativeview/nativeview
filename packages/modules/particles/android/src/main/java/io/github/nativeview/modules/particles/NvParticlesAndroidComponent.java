package io.github.nativeview.modules.particles;

import android.content.Context;
import android.view.View;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.particles.generated.NvParticlesTables;

/**
 * Android Views {@link NvAndroidNativeViewComponent} plugin for {@code nv.particles}.
 */
public final class NvParticlesAndroidComponent implements NvAndroidNativeViewComponent {
    @Override
    public Key64 tableKey() {
        return NvParticlesTables.Particles.KEY;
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
        final NvParticlesView view = new NvParticlesView(context, nodeId);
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
        if (!(view instanceof NvParticlesView)) return;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        ((NvParticlesView) view).applyProps(ParticlesProps.decode(table, row), density);
    }

    @Override
    public void unmount(View view, int nodeId) {
        if (view instanceof NvParticlesView) {
            ((NvParticlesView) view).detach();
        }
    }

    @Override
    public void clear() {}
}
