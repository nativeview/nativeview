package io.github.nativeview.modules.nativecomponent;

import android.content.Context;
import android.view.View;
import android.view.ViewGroup;

/**
 * Creates and updates the native Android {@link View}s of one {@code nv.native_component} name
 * (the React Native {@code codegenNativeComponent} name), registered in
 * {@link NvNativeComponentRegistry}. {@code props} are {@code NvBinValue} map bytes the factory
 * decodes itself. All calls happen on the UI thread.
 */
public interface NvNativeComponentFactory {
    /** Reports a component event to the runtime: custom event {@code name} (e.g. {@code onChange}) with payload {@code data}. */
    @FunctionalInterface
    interface Emitter {
        /**
         * Sends custom event {@code name} with {@code NvBinValue} payload {@code data} ({@code null}: none)
         * to the node; {@code false} when dropped (view destroyed, host reconciling, or dispatch failed).
         */
        boolean emit(String name, byte[] data);
    }

    /** Creates the view for {@code props}; {@code emit} stays valid until {@link #release}. */
    View create(Context context, byte[] props, Emitter emit);

    /** Re-feeds changed {@code props} to a view this factory created. */
    void update(View view, byte[] props);

    /**
     * Drops per-view state of a view this factory created once its node unmounts (default: none).
     * The host owns the {@link View} itself and detaches it; do not remove it from its parent.
     */
    default void release(View view) {}

    /** Where the node's NV children mount (default: the view itself when it is a {@link ViewGroup}). */
    default ViewGroup childContainer(View view) {
        return view instanceof ViewGroup ? (ViewGroup) view : null;
    }
}
