package io.github.nativeview.android.internal;

import android.view.View;
import android.view.ViewGroup;
import android.widget.TextView;

import io.github.nativeview.android.NvAndroidComponent;
import io.github.nativeview.host.SceneSemantics.Kind;
import io.github.nativeview.host.Transform2D;
import io.github.nativeview.host.generated.NvTables;

/** One live node's realized View and what {@code NvSceneRenderer} last applied to it. */
public final class NvViewNode {
    public final int id;
    public final Kind kind;
    public final View view;
    /** Children host (the scroll content for scroll containers, else the view itself). */
    public final ViewGroup content;
    /** Owned text child when a container/scroll node also carries non-empty {@code nv.text}. */
    public TextView ownText;
    /** `nv.scroll.axes` the scroll view was built for. */
    public final int axes;
    /** A component shows {@link #view} in a window of its own: the renderer styles it, but neither parents nor places it. */
    public boolean hostedElsewhere;
    /** The engine said that this can have the focus ({@code focusable}) when it was last drawn. */
    public boolean takesFocus;
    /** Where the runtime has this scroll view (dp): the place that it was given, or that the view told last. */
    public float scrollX;
    public float scrollY;
    public boolean isRtl;
    public float rtlOriginShiftDp;
    public int lastScrollViewportWidthPx = -1;
    /** Pending layout listener waiting to apply a deferred scroll offset once {@code view} lays out. */
    public View.OnLayoutChangeListener pendingScrollListener;
    public View pendingScrollView;
    public boolean scrollPaging;
    public int scrollSnapAxis;
    public float dragStartScrollX;
    public float dragStartScrollY;
    public boolean flingSnapped;
    public float userScrollMinX;
    public float userScrollMaxX;
    public float userScrollMinY;
    public float userScrollMaxY;
    public boolean hasUserScrollRange;
    public int keyboardDismissMode;
    public boolean wantsScrollSnap;
    public boolean wantsScrollPrepare;
    public int lastRequestedSeq;

    /** People have scrolled to {@code (x, y)}, and an answer to a step on the way there comes too late. */
    public void scrolledTo(float x, float y) {
        final boolean isFirst = !hasUserScrollRange;
        hasUserScrollRange = true;
        userScrollMinX = Math.min(isFirst ? scrollX : userScrollMinX, x);
        userScrollMaxX = Math.max(isFirst ? scrollX : userScrollMaxX, x);
        userScrollMinY = Math.min(isFirst ? scrollY : userScrollMinY, y);
        userScrollMaxY = Math.max(isFirst ? scrollY : userScrollMaxY, y);
        scrollX = x;
        scrollY = y;
    }

    public boolean hasScrollSnap() {
        return scrollPaging || scrollSnapAxis != NvTables.Values.ScrollSnapAxis.NONE;
    }
    public final NvViewStyle.ViewState style = new NvViewStyle.ViewState();
    /** Renderer pass that last synced this node / sized or laid out its scroll content. */
    public int boundPass;
    public int sizedPass;
    public int layoutPass;
    public float x;
    public float y;
    public float w = -1f;
    public float h = -1f;
    public int zIndex;
    public long paintRank;
    public int layoutOrder;
    public int sceneParentId;
    public boolean orderedContainer;
    public boolean orderedContainerKnown;
    public int stackingBarrierBits;
    public int stackingHostId;
    public float promotedX;
    public float promotedY;
    /** Sealed {@code nv.transform} last painted ({@link NvViewTransform}); identity without a row. */
    public final Transform2D transform = new Transform2D();
    /** True when {@link NvViewTransform} hid this view via {@code backface-visibility: hidden}. */
    public boolean backfaceCulled;
    /** True when this node established a 3D perspective stage or {@code preserve-3d} context on its last apply. */
    public boolean had3DContext;
    /** True when this node is an enabled, non-text interactive activation control (Enter/Space). */
    public boolean interactiveActivation;

    /** Published table slot for a component node, or {@code -1} for core views. */
    public final int componentSlot;
    /** Optional native-view component subtag ({@code 0} for paint and core views). */
    public final int componentSubtag;
    /** Registered component realizing this node, or {@code null} for core views. */
    public final NvAndroidComponent component;

    public NvViewNode(int id, Kind kind, View view, ViewGroup content, int axes) {
        this(id, kind, view, content, axes, -1, 0, null);
    }

    public NvViewNode(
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
