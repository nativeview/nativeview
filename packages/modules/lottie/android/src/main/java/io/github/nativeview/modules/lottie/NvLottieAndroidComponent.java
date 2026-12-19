package io.github.nativeview.modules.lottie;

import android.content.Context;
import android.view.View;

import java.nio.ByteBuffer;

import io.github.nativeview.android.NvAndroidNativeViewComponent;
import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.Key64;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/** Android Views {@link NvAndroidNativeViewComponent} plugin for {@code nv.lottie}. */
public final class NvLottieAndroidComponent implements NvAndroidNativeViewComponent {
    @Override
    public Key64 tableKey() {
        return NvLottieTables.Lottie.KEY;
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
        final NvLottieView view = new NvLottieView(context);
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
        if (!(view instanceof NvLottieView)) return;
        final int nodeIndex = scene.resolve(nodeId);
        if (nodeIndex <= 0) return;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return;
        final LottieProps props = LottieProps.decode(table, row);
        ByteBuffer payload = null;
        final boolean dirtyRes = props.assetId != 0 && (full || scene.isResourceDirty(props.assetId));
        if (props.assetId != 0) {
            final ByteBuffer raw = host.resource(props.assetId);
            if (raw != null && host.resourceKind().equals(NvLottieTables.Lottie.ASSET_RESOURCE_KIND)) {
                payload = raw;
            }
        }
        ((NvLottieView) view).applyProps(nodeId, host, props, payload, dirtyRes);
    }

    @Override
    public void unmount(View view, int nodeId) {
        if (view instanceof NvLottieView) {
            ((NvLottieView) view).detach();
        }
    }

    @Override
    public void clear() {}
}
