package dev.nve.android;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

import dev.nve.host.FrameHost;
import dev.nve.host.SceneReader;
import dev.nve.host.TableReader;

/**
 * Pluggable native Android {@link View} component (e.g. {@code WebView}, {@code Video},
 * {@code Camera}, OS-material {@code Blur}) realized directly in the retained view hierarchy.
 */
public interface NveAndroidNativeViewComponent extends NveAndroidComponent {
    /** Optional subtag discriminating distinct native view subtypes within one table (default {@code 0}). */
    default int subtag(SceneReader scene, TableReader table, int nodeIndex) { return 0; }

    /** Creates and initially binds the native {@link View} for {@code nodeId}. */
    View mount(Context context, int nodeId, int subtag, SceneReader scene, TableReader table, FrameHost host, float density);

    /** Synchronizes a dirty or full-frame node's existing native {@link View} from {@code table}. */
    void sync(View view, int nodeId, SceneReader scene, TableReader table, FrameHost host, float density, boolean full);

    /** Tears down a removed or detached node's native {@link View}. */
    void unmount(View view, int nodeId);

    /** Notifies a native-view component of an in-place resource mutation during a delta frame. */
    default void onDirtyResource(int resourceId, SceneReader scene, TableReader table, FrameHost host, float density) {}

    /** Optional child container if this native view hosts NVE child views (default {@code null}). */
    default ViewGroup childContainer(View view) { return null; }
}
