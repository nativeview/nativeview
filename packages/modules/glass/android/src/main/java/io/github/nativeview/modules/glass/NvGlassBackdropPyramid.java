package io.github.nativeview.modules.glass;

import android.annotation.TargetApi;
import android.graphics.Canvas;
import android.graphics.RecordingCanvas;
import android.graphics.RenderEffect;
import android.graphics.RenderNode;
import android.graphics.Shader;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;

import java.util.WeakHashMap;

/**
 * Shared per-root O(1) 2-level downsampled backdrop blur pyramid for Android 12+ (API 31+)
 * {@link NvGlassSurfaceView} instances.
 *
 * <p>Rather than capturing and blurring the backdrop independently for every glass surface
 * ({@code O(N)}), all glass views sharing an ancestor root reuse a single pair of downsampled
 * {@link RenderNode}s ({@code mip0} at {@code 1/2} scale for light Clear blur, {@code mip1} at
 * {@code 1/4} scale for Regular/Tinted blur). The pyramid rebuilds at most once per dirty layout
 * / scroll / property frame ({@code 0 Hz} at rest).
 */
@TargetApi(31)
final class NvGlassBackdropPyramid {
    private static final WeakHashMap<ViewGroup, NvGlassBackdropPyramid> BY_ROOT = new WeakHashMap<>();
    private static boolean capturingBackdrop;

    static boolean isCapturing() {
        return capturingBackdrop;
    }

    private final RenderNode mip0 = new RenderNode("nv.glass.pyramid.mip0");
    private final RenderNode mip1 = new RenderNode("nv.glass.pyramid.mip1");
    private final int[] rootLoc = new int[2];

    private int cachedWidth;
    private int cachedHeight;
    private float cachedDensity;
    private long lastBuildFrameToken = -1L;
    private boolean dirty = true;
    private long buildCount;

    static NvGlassBackdropPyramid forRoot(ViewGroup root) {
        NvGlassBackdropPyramid pyramid = BY_ROOT.get(root);
        if (pyramid == null) {
            pyramid = new NvGlassBackdropPyramid();
            BY_ROOT.put(root, pyramid);
        }
        return pyramid;
    }

    static ViewGroup findRootGroup(View view) {
        View cur = view;
        ViewGroup top = null;
        ViewParent p = cur.getParent();
        while (p instanceof ViewGroup) {
            top = (ViewGroup) p;
            p = top.getParent();
        }
        return top;
    }

    void markDirty() {
        dirty = true;
    }

    long buildCount() {
        return buildCount;
    }

    int rootWindowX() {
        return rootLoc[0];
    }

    int rootWindowY() {
        return rootLoc[1];
    }

    /**
     * Ensures the shared downsampled blur pyramid is populated for the current dirty frame token.
     * Multiple glass views calling this during the same frame share one {@code O(1)} rebuild.
     */
    boolean ensureBuilt(ViewGroup root, float density, long frameToken) {
        final int w = root.getWidth();
        final int h = root.getHeight();
        if (w <= 0 || h <= 0) return false;
        final boolean geometryChanged = (w != cachedWidth || h != cachedHeight
                || Float.floatToRawIntBits(density) != Float.floatToRawIntBits(cachedDensity));
        if (!dirty && !geometryChanged && lastBuildFrameToken == frameToken
                && mip0.hasDisplayList() && mip1.hasDisplayList()) {
            return true;
        }
        if (!dirty && !geometryChanged && mip0.hasDisplayList() && mip1.hasDisplayList()) {
            // At rest: backdrop has not been invalidated since last build.
            return true;
        }

        root.getLocationInWindow(rootLoc);
        final int w0 = Math.max(1, (w + 1) / 2);
        final int h0 = Math.max(1, (h + 1) / 2);
        final int w1 = Math.max(1, (w0 + 1) / 2);
        final int h1 = Math.max(1, (h0 + 1) / 2);

        // Pass 1 (1/2 scale): draw root excluding live glass surfaces + light blur (~4 dp).
        final float sigma0 = Math.max(1.5f, 2.2f * density);
        mip0.setPosition(0, 0, w0, h0);
        mip0.setRenderEffect(RenderEffect.createBlurEffect(sigma0, sigma0, Shader.TileMode.CLAMP));
        final RecordingCanvas rc0 = mip0.beginRecording(w0, h0);
        final boolean prevCapturing = capturingBackdrop;
        capturingBackdrop = true;
        try {
            rc0.scale((float) w0 / w, (float) h0 / h);
            root.draw(rc0);
        } finally {
            capturingBackdrop = prevCapturing;
            mip0.endRecording();
        }

        // Pass 2 (1/4 scale): downsample mip0 + deeper blur (~12 dp effective).
        final float sigma1 = Math.max(2.0f, 3.4f * density);
        mip1.setPosition(0, 0, w1, h1);
        mip1.setRenderEffect(RenderEffect.createBlurEffect(sigma1, sigma1, Shader.TileMode.CLAMP));
        final RecordingCanvas rc1 = mip1.beginRecording(w1, h1);
        try {
            rc1.scale((float) w1 / w0, (float) h1 / h0);
            rc1.drawRenderNode(mip0);
        } finally {
            mip1.endRecording();
        }

        cachedWidth = w;
        cachedHeight = h;
        cachedDensity = density;
        lastBuildFrameToken = frameToken;
        dirty = false;
        buildCount++;
        return true;
    }

    /**
     * Draws the shared blurred pyramid level matching {@code blurSigmaDp} aligned into a glass
     * view whose window origin is {@code (viewWinX, viewWinY)}.
     */
    void drawLevelInto(Canvas target, int viewWinX, int viewWinY, float blurSigmaDp) {
        final boolean useMip0 = blurSigmaDp <= 6.5f;
        final RenderNode mip = useMip0 ? mip0 : mip1;
        if (!mip.hasDisplayList() || cachedWidth <= 0 || cachedHeight <= 0) return;
        final float mipW = Math.max(1, mip.getWidth());
        final float mipH = Math.max(1, mip.getHeight());
        final int save = target.save();
        target.translate(rootLoc[0] - viewWinX, rootLoc[1] - viewWinY);
        target.scale(cachedWidth / mipW, cachedHeight / mipH);
        target.drawRenderNode(mip);
        target.restoreToCount(save);
    }
}
