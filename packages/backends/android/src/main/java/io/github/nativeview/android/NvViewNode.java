package io.github.nativeview.android;

import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import io.github.nativeview.host.SceneSemantics.Kind;

/** One live node's realized View and what {@link NvSceneRenderer} last applied to it. */
final class NvViewNode {
    final int id;
    final Kind kind;
    final View view;
    /** Children host (the scroll content for scroll containers, else the view itself). */
    final ViewGroup content;
    /** Owned text child when a container/scroll node also carries non-empty {@code nv.text}. */
    TextView ownText;
    /** `nv.scroll.axes` the scroll view was built for. */
    final int axes;
    /** Runtime scroll offset (dp) last applied to a scroll view. */
    float scrollX;
    float scrollY;
    /** A scroll offset waits for the view's next layout (before it, a scroll view clamps to 0). */
    boolean scrollPending;
    boolean scrollPaging;
    boolean wantsScrollSnap;
    boolean scrollDisabled;
    final NvViewStyle.ViewState style = new NvViewStyle.ViewState();
    /** Renderer pass that last synced this node / sized its scroll content. */
    int boundPass;
    int sizedPass;
    float x;
    float y;
    float w = -1f;
    float h = -1f;

    /** Published table slot for a component node, or {@code -1} for core views. */
    final int componentSlot;
    /** Optional native-view component subtag ({@code 0} for paint and core views). */
    final int componentSubtag;
    /** Registered component realizing this node, or {@code null} for core views. */
    final NvAndroidComponent component;

    NvViewNode(int id, Kind kind, View view, ViewGroup content, int axes) {
        this(id, kind, view, content, axes, -1, 0, null);
    }

    NvViewNode(
            int id,
            Kind kind,
            View view,
            ViewGroup content,
            int axes,
            int componentSlot,
            int componentSubtag,
            NvAndroidComponent component) {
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
