package dev.nve.android;

import android.view.View;
import android.view.ViewGroup;

import dev.nve.host.SceneSemantics.Kind;

/** One live node's realized View and what {@link NveSceneRenderer} last applied to it. */
final class NveViewNode {
    final int id;
    final Kind kind;
    final View view;
    /** Children host (the scroll content for scroll containers, else the view itself). */
    final ViewGroup content;
    /** `nve.scroll.axes` the scroll view was built for. */
    final int axes;
    /** Runtime scroll offset (dp) last applied to a scroll view. */
    float scrollX;
    float scrollY;
    /** A scroll offset waits for the view's next layout (before it, a scroll view clamps to 0). */
    boolean scrollPending;
    final NveViewStyle.ViewState style = new NveViewStyle.ViewState();
    /** Resource id an image / canvas shows ({@code 0}: none). */
    int resourceId;
    /** Monotonic per-node async image load sequence (fences stale completions without touching {@code view.setTag}). */
    long imageRequestSeq;
    /** Renderer pass that last read this node's resource bytes / sized its scroll content. */
    int boundPass;
    int sizedPass;
    /** Runtime value of an input as of the last applied frame. */
    String value = "";
    /** Last committed text value sent to or accepted from the runtime (dedupes submit/finishComposingText). */
    String lastDispatchedValue = "";
    float x;
    float y;
    float w = -1f;
    float h = -1f;

    /** Published table slot for a component node, or {@code -1} for core views. */
    final int componentSlot;
    /** Optional native-view component subtag ({@code 0} for paint and core views). */
    final int componentSubtag;
    /** Registered component realizing this node, or {@code null} for core views. */
    final NveAndroidComponent component;

    NveViewNode(int id, Kind kind, View view, ViewGroup content, int axes) {
        this(id, kind, view, content, axes, -1, 0, null);
    }

    NveViewNode(
            int id,
            Kind kind,
            View view,
            ViewGroup content,
            int axes,
            int componentSlot,
            int componentSubtag,
            NveAndroidComponent component) {
        this.id = id;
        this.kind = kind;
        this.view = view;
        this.content = content;
        this.axes = axes;
        this.componentSlot = componentSlot;
        this.componentSubtag = componentSubtag;
        this.component = component;
    }
}
