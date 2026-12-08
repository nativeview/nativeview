package io.github.nativeview.android;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;

/**
 * Pluggable native Android {@link View} component (e.g. {@code WebView}, {@code Video},
 * {@code Camera}, OS-material {@code Blur}) realized directly in the retained view hierarchy.
 */
public interface NvAndroidNativeViewComponent extends NvAndroidComponent {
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

    /** Optional child container if this native view hosts NV child views (default {@code null}). */
    default ViewGroup childContainer(View view) { return null; }

    /** Returns {@code true} when inherited {@code nv.typography} changes must re-sync this component's views. */
    default boolean watchesTypography() { return false; }

    /** Returns {@code true} when child-list or child visibility changes must re-sync this component's views. */
    default boolean watchesChildren() { return false; }

    /** Returns {@code true} when this component resolves its own background/alpha chrome over {@code nv.visual}. */
    default boolean ownsVisualStyle() { return false; }

    /** Subtag-aware variant of {@link #ownsVisualStyle()} (default delegates to {@link #ownsVisualStyle()}). */
    default boolean ownsVisualStyle(int subtag) { return ownsVisualStyle(); }

    /** Returns {@code true} when this component should always bind renderer press dispatch (with raw-pointer suppression and ancestor-enabled checks) and run {@link #sync} after {@code NvViewA11y} on mount. */
    default boolean handlesPress() { return false; }

    /** Returns {@code true} when this component owns its view's click listener (prevents renderer {@code setOnClickListener} from overwriting it or throwing on {@code AdapterView}). */
    default boolean ownsClickListener(int subtag) { return false; }

    /**
     * Returns {@code true} when this component's native {@link View} directly handles primary
     * pointer gestures for {@code subtag}, so {@link NvOverlayLayer} yields raw-pointer forwarding
     * (preserving top-layer light-dismiss and modal barriers when overlays are open).
     */
    default boolean ownsNativePointer(View view, int subtag) { return false; }

    /** Called before {@link NvSceneRenderer} starts applying a frame (callbacks during reconciliation are not user input). */
    default void onReconcileStart() {}

    /** Called after {@link NvSceneRenderer} finishes applying a frame. */
    default void onReconcileEnd() {}

    /** Requests native input focus for {@code view}, falling back to {@link View#requestFocusFromTouch()} in touch mode. */
    default boolean focus(View view) {
        if (view == null || !view.isFocusable()) return false;
        return view.requestFocus() || view.requestFocusFromTouch();
    }

    /** Clears native input focus from {@code view} (default delegates to {@link View#clearFocus()}). */
    default boolean blur(View view) { if (view == null) return false; view.clearFocus(); return true; }
}
