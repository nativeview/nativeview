package io.github.nativeview.modules.glass;

import android.annotation.TargetApi;
import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RecordingCanvas;
import android.graphics.RectF;
import android.graphics.RenderEffect;
import android.graphics.RenderNode;
import android.graphics.RuntimeShader;
import android.graphics.Shader;
import android.os.Build;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.ViewTreeObserver;
import android.widget.FrameLayout;

import io.github.nativeview.host.ClipGeometry;
import io.github.nativeview.host.Rgba;

/**
 * Native Android Views Liquid Glass surface ({@code nv.glass}):
 * <ul>
 *   <li>API 33+ (Android 13+): samples the shared per-root O(1) {@link NvGlassBackdropPyramid}
 *       through an AGSL {@link RuntimeShader} for analytical SDF lens refraction, RGB chromatic
 *       edge dispersion, saturation/brightness lift, tint, dual opposing specular rim, and
 *       smooth-union sibling merging (0 Hz at rest).</li>
 *   <li>API 31-32: samples the shared {@link NvGlassBackdropPyramid} blur + translucent tint +
 *       dual-angle specular rim.</li>
 *   <li>API &lt; 31: translucent frost + tint + dual-angle specular rim fallback.</li>
 * </ul>
 */
public final class NvGlassSurfaceView extends FrameLayout {
    public static final String LIQUID_GLASS_AGSL =
            "uniform shader uBackdrop;\n"
          + "uniform float2 uSize;\n"
          + "uniform float4 uParams;   // (radiusPx, continuous, dispPx, specular)\n"
          + "uniform float4 uOptics;   // (saturation, brightness, baseTintAlpha, interactive)\n"
          + "uniform float4 uTint;     // (r, g, b, a)\n"
          + "uniform float2 uMerge;    // (sibCount, mergeKPx)\n"
          + "uniform float4 uSib0;     // (cx, cy, hw, hh) in local px\n"
          + "uniform float4 uSib1;\n"
          + "uniform float4 uSib2;\n"
          + "uniform float4 uSib3;\n"
          + "uniform float4 uSibR;     // (r0, r1, r2, r3)\n"
          + "float sdBox(float2 p, float2 b, float r, float cont) {\n"
          + "    float cr = clamp(r, 0.0, min(b.x, b.y));\n"
          + "    float2 q = abs(p) - (b - float2(cr));\n"
          + "    float2 o = max(q, float2(0.0));\n"
          + "    float outside = cont > 0.5 ? pow(pow(o.x, 3.6) + pow(o.y, 3.6) + 1e-5, 1.0 / 3.6) : length(o);\n"
          + "    return outside + min(max(q.x, q.y), 0.0) - cr;\n"
          + "}\n"
          + "float sminPoly(float a, float b, float k) {\n"
          + "    if (k <= 0.001) return min(a, b);\n"
          + "    float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);\n"
          + "    return mix(b, a, h) - k * h * (1.0 - h);\n"
          + "}\n"
          + "float evalSdf(float2 coord) {\n"
          + "    float2 halfExt = uSize * 0.5;\n"
          + "    float d = sdBox(coord - halfExt, halfExt, uParams.x, uParams.y);\n"
          + "    int n = int(uMerge.x + 0.5);\n"
          + "    float k = uMerge.y;\n"
          + "    if (n > 0) d = sminPoly(d, sdBox(coord - uSib0.xy, uSib0.zw, uSibR.x, uParams.y), k);\n"
          + "    if (n > 1) d = sminPoly(d, sdBox(coord - uSib1.xy, uSib1.zw, uSibR.y, uParams.y), k);\n"
          + "    if (n > 2) d = sminPoly(d, sdBox(coord - uSib2.xy, uSib2.zw, uSibR.z, uParams.y), k);\n"
          + "    if (n > 3) d = sminPoly(d, sdBox(coord - uSib3.xy, uSib3.zw, uSibR.w, uParams.y), k);\n"
          + "    return d;\n"
          + "}\n"
          + "half4 main(float2 coord) {\n"
          + "    half4 orig = uBackdrop.eval(coord);\n"
          + "    float d = evalSdf(coord);\n"
          + "    float cov = smoothstep(0.75, -0.75, d);\n"
          + "    if (cov <= 0.001) return orig;\n"
          + "    float eps = 0.85;\n"
          + "    float gx = evalSdf(coord + float2(eps, 0.0)) - evalSdf(coord - float2(eps, 0.0));\n"
          + "    float gy = evalSdf(coord + float2(0.0, eps)) - evalSdf(coord - float2(0.0, eps));\n"
          + "    float2 normal = float2(gx, gy) / max(length(float2(gx, gy)), 1e-4);\n"
          + "    float bevel = clamp(18.0, 2.0, min(uSize.x, uSize.y) * 0.48);\n"
          + "    float edgeT = clamp(1.0 - (-d / bevel), 0.0, 1.0);\n"
          + "    float dome = edgeT * edgeT * (3.0 - 2.0 * edgeT);\n"
          + "    float2 refractOff = -normal * (dome * uParams.z);\n"
          + "    half4 sR = uBackdrop.eval(coord + refractOff * 1.08);\n"
          + "    half4 sG = uBackdrop.eval(coord + refractOff);\n"
          + "    half4 sB = uBackdrop.eval(coord + refractOff * 0.92);\n"
          + "    float3 rgb = float3(sR.r, sG.g, sB.b);\n"
          + "    float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));\n"
          + "    rgb = mix(float3(luma), rgb, uOptics.x) * uOptics.y;\n"
          + "    rgb = mix(rgb, float3(1.0), uOptics.z);\n"
          + "    if (uTint.a > 0.001) rgb = mix(rgb, uTint.rgb, uTint.a);\n"
          + "    float outerEdge = smoothstep(-2.4, -0.25, d) * smoothstep(0.6, -0.15, d);\n"
          + "    rgb *= 1.0 - outerEdge * 0.08;\n"
          + "    float rimBand = smoothstep(-2.8, -0.4, d) * smoothstep(0.55, -0.25, d);\n"
          + "    float keyAmt = pow(max(dot(normal, float2(-0.7071, -0.7071)), 0.0), 2.2) * 0.44;\n"
          + "    float fillAmt = pow(max(dot(normal, float2(0.7071, 0.7071)), 0.0), 2.5) * 0.24;\n"
          + "    float rimLight = rimBand * (0.08 + keyAmt + fillAmt) * uParams.w * (uOptics.w > 0.5 ? 1.15 : 1.0);\n"
          + "    rgb = clamp(rgb + float3(rimLight), 0.0, 1.0);\n"
          + "    return mix(orig, half4(half3(rgb), 1.0), half(cov));\n"
          + "}\n";

    @TargetApi(33)
    private static final class Api33 {
        static RenderEffect createLiquidGlassEffect(
                RuntimeShader shader,
                float w,
                float h,
                float radiusPx,
                boolean continuous,
                float dispPx,
                float specular,
                float saturation,
                float brightness,
                float baseTintAlpha,
                boolean interactive,
                int tintRgba,
                float[] sibRects,
                float[] sibRadii,
                int sibCount,
                float mergeKPx) {
            shader.setFloatUniform("uSize", w, h);
            shader.setFloatUniform("uParams", radiusPx, continuous ? 1f : 0f, dispPx, specular);
            shader.setFloatUniform("uOptics", saturation, brightness, baseTintAlpha, interactive ? 1f : 0f);
            final float tr = (tintRgba & 0xFF) / 255f;
            final float tg = ((tintRgba >>> 8) & 0xFF) / 255f;
            final float tb = ((tintRgba >>> 16) & 0xFF) / 255f;
            final float ta = ((tintRgba >>> 24) & 0xFF) / 255f;
            shader.setFloatUniform("uTint", tr, tg, tb, ta);
            shader.setFloatUniform("uMerge", (float) sibCount, sibCount > 0 ? mergeKPx : 0f);
            shader.setFloatUniform("uSib0", sibRects[0], sibRects[1], sibRects[2], sibRects[3]);
            shader.setFloatUniform("uSib1", sibRects[4], sibRects[5], sibRects[6], sibRects[7]);
            shader.setFloatUniform("uSib2", sibRects[8], sibRects[9], sibRects[10], sibRects[11]);
            shader.setFloatUniform("uSib3", sibRects[12], sibRects[13], sibRects[14], sibRects[15]);
            shader.setFloatUniform("uSibR", sibRadii[0], sibRadii[1], sibRadii[2], sibRadii[3]);
            return RenderEffect.createRuntimeShaderEffect(shader, "uBackdrop");
        }
    }

    private final FrameLayout contentContainer;
    private final Path clipPath = new Path();
    private final RectF clipRect = new RectF();
    private final Paint fillPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint rimPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final int[] selfLoc = new int[2];
    private final float[] sibRects = new float[16];
    private final float[] sibRadii = new float[4];

    private GlassProps props;
    private float density = 1f;
    private RenderNode glassNode;
    private Object runtimeShader; // RuntimeShader on API 33+
    private boolean shaderCompileFailed;
    private ViewTreeObserver.OnScrollChangedListener scrollListener;
    private ViewTreeObserver observer;
    private boolean agslActive;
    private boolean nodeDirty = true;
    private long dirtyEpoch = 1L;

    public NvGlassSurfaceView(Context context) {
        super(context);
        setWillNotDraw(false);
        fillPaint.setStyle(Paint.Style.FILL);
        rimPaint.setStyle(Paint.Style.STROKE);
        contentContainer = new FrameLayout(context);
        contentContainer.setClipChildren(false);
        contentContainer.setClipToPadding(false);
        addView(contentContainer, new LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }

    public ViewGroup contentContainer() { return contentContainer; }
    public GlassProps currentProps() { return props; }
    public boolean isAgslActive() { return agslActive; }

    public void applyProps(GlassProps next) {
        final float d = getResources() != null && getResources().getDisplayMetrics() != null
                ? getResources().getDisplayMetrics().density
                : 1f;
        applyProps(next, d);
    }

    public void applyProps(GlassProps next, float nextDensity) {
        final float d = Float.isFinite(nextDensity) && nextDensity > 0f ? nextDensity : 1f;
        if (props != null && props.equals(next) && Float.floatToRawIntBits(density) == Float.floatToRawIntBits(d)) {
            return;
        }
        props = next;
        density = d;
        setAlpha(next.opacity);
        setVisibility(next.visible ? VISIBLE : INVISIBLE);
        if (next.hasEffect() && Build.VERSION.SDK_INT >= 31) {
            if (glassNode == null) glassNode = new RenderNode("nv.glass.surface");
            if (Build.VERSION.SDK_INT >= 33 && runtimeShader == null && !shaderCompileFailed) {
                try {
                    runtimeShader = new RuntimeShader(LIQUID_GLASS_AGSL);
                } catch (IllegalArgumentException | UnsupportedOperationException e) {
                    // Defensive fallback for drivers or Robolectric native runtimes whose SkSL
                    // compiler rejects child-shader `.eval()` (robolectric/robolectric#9691).
                    shaderCompileFailed = true;
                }
            }
            attachScrollObserver();
            markPyramidAndSelfDirty();
        } else {
            detachScrollObserver();
            glassNode = null;
            agslActive = false;
        }
        invalidate();
    }

    public void detach() {
        detachScrollObserver();
        glassNode = null;
        agslActive = false;
        props = null;
    }

    private void markPyramidAndSelfDirty() {
        nodeDirty = true;
        dirtyEpoch++;
        if (Build.VERSION.SDK_INT >= 31) {
            final ViewGroup root = NvGlassBackdropPyramid.findRootGroup(this);
            if (root != null) {
                NvGlassBackdropPyramid.forRoot(root).markDirty();
            }
        }
    }

    private void attachScrollObserver() {
        if (scrollListener != null || !isAttachedToWindow()) return;
        observer = getViewTreeObserver();
        // Dirty-only scroll invalidation: 0 Hz at rest when nothing scrolls or changes layout.
        scrollListener = () -> {
            if (props != null && props.hasEffect() && isAttachedToWindow() && isShown()) {
                markPyramidAndSelfDirty();
                invalidate();
            }
        };
        observer.addOnScrollChangedListener(scrollListener);
    }

    private void detachScrollObserver() {
        if (observer != null && observer.isAlive() && scrollListener != null) {
            observer.removeOnScrollChangedListener(scrollListener);
        }
        observer = null;
        scrollListener = null;
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        super.onLayout(changed, left, top, right, bottom);
        if (changed && props != null && props.hasEffect()) {
            markPyramidAndSelfDirty();
        }
    }

    private int collectSiblings() {
        if (props == null) return 0;
        final ViewParent parent = getParent();
        if (!(parent instanceof ViewGroup)) return 0;
        final ViewGroup vg = (ViewGroup) parent;
        final boolean inContainer = (vg.getParent() instanceof NvGlassSurfaceView)
                && ((NvGlassSurfaceView) vg.getParent()).props != null
                && ((NvGlassSurfaceView) vg.getParent()).props.isContainer();
        final int myGroup = props.mergeGroup;
        if (!inContainer && myGroup == 0) return 0;

        int count = 0;
        final int n = vg.getChildCount();
        for (int i = 0; i < n && count < 4; i++) {
            final View sib = vg.getChildAt(i);
            if (sib == this || !(sib instanceof NvGlassSurfaceView)) continue;
            final NvGlassSurfaceView gv = (NvGlassSurfaceView) sib;
            if (gv.props == null || !gv.props.hasEffect()) continue;
            if (!inContainer && gv.props.mergeGroup != myGroup) continue;
            final float cx = (gv.getLeft() - getLeft()) + gv.getWidth() * 0.5f;
            final float cy = (gv.getTop() - getTop()) + gv.getHeight() * 0.5f;
            sibRects[count * 4] = cx;
            sibRects[count * 4 + 1] = cy;
            sibRects[count * 4 + 2] = gv.getWidth() * 0.5f;
            sibRects[count * 4 + 3] = gv.getHeight() * 0.5f;
            sibRadii[count] = GlassProps.clampCornerRadius(gv.props.cornerRadiusDp * density, gv.getWidth(), gv.getHeight());
            count++;
        }
        return count;
    }

    @TargetApi(31)
    private boolean ensureGlassRenderNode(int w, int h) {
        if (glassNode == null || props == null) return false;
        final ViewGroup root = NvGlassBackdropPyramid.findRootGroup(this);
        if (root == null) return false;

        final NvGlassBackdropPyramid pyramid = NvGlassBackdropPyramid.forRoot(root);
        if (!pyramid.ensureBuilt(root, density, dirtyEpoch)) return false;

        if (!nodeDirty && glassNode.hasDisplayList()) {
            return true;
        }

        final float radiusPx = GlassProps.clampCornerRadius(props.cornerRadiusDp * density, w, h);
        if (Build.VERSION.SDK_INT >= 33 && runtimeShader instanceof RuntimeShader) {
            final int sibCount = collectSiblings();
            final float mergeK = props.mergeSpacingDp * density;
            glassNode.setRenderEffect(Api33.createLiquidGlassEffect(
                    (RuntimeShader) runtimeShader, w, h, radiusPx, props.continuousCorners,
                    props.displacementDp() * density, props.resolvedSpecular(), props.saturation(),
                    props.isInteractive() ? 1.07f : 1.04f, props.baseTintAlpha(), props.isInteractive(),
                    props.effectiveTintRgba(), sibRects, sibRadii, sibCount, mergeK));
            agslActive = true;
        } else {
            glassNode.setRenderEffect(null);
            agslActive = false;
        }

        glassNode.setPosition(0, 0, w, h);
        final RecordingCanvas rc = glassNode.beginRecording(w, h);
        try {
            getLocationInWindow(selfLoc);
            pyramid.drawLevelInto(rc, selfLoc[0], selfLoc[1], props.blurSigmaDp());
        } finally {
            glassNode.endRecording();
        }
        nodeDirty = false;
        return true;
    }

    private void buildClipPath(float w, float h, float rPx) {
        clipPath.rewind();
        clipRect.set(0f, 0f, w, h);
        if (rPx > 0f) {
            if (props != null && props.continuousCorners) {
                ClipGeometry.emitContinuousRRect(0f, 0f, w, h, rPx, new ClipGeometry.PathSink() {
                    @Override public void moveTo(float px, float py) { clipPath.moveTo(px, py); }
                    @Override public void lineTo(float px, float py) { clipPath.lineTo(px, py); }
                    @Override public void cubicTo(float c1x, float c1y, float c2x, float c2y, float px, float py) {
                        clipPath.cubicTo(c1x, c1y, c2x, c2y, px, py);
                    }
                    @Override public void close() { clipPath.close(); }
                });
            } else {
                clipPath.addRoundRect(clipRect, rPx, rPx, Path.Direction.CW);
            }
        } else {
            clipPath.addRect(clipRect, Path.Direction.CW);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (props == null || !props.hasEffect()) return;
        if (Build.VERSION.SDK_INT >= 31 && NvGlassBackdropPyramid.isCapturing()) return;
        final int w = getWidth(), h = getHeight();
        if (w <= 0 || h <= 0) return;
        final float rPx = GlassProps.clampCornerRadius(props.cornerRadiusDp * density, w, h);
        buildClipPath(w, h, rPx);

        final int save = canvas.save();
        canvas.clipPath(clipPath);
        if (Build.VERSION.SDK_INT >= 31 && glassNode != null && canvas.isHardwareAccelerated()
                && ensureGlassRenderNode(w, h)) {
            canvas.drawRenderNode(glassNode);
            if (!agslActive) {
                drawFallbackTintAndRim(canvas, w, h, rPx);
            }
        } else {
            drawFallbackTintAndRim(canvas, w, h, rPx);
        }
        canvas.restoreToCount(save);
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        if (Build.VERSION.SDK_INT >= 31 && NvGlassBackdropPyramid.isCapturing()
                && props != null && props.hasEffect()) {
            return;
        }
        super.dispatchDraw(canvas);
    }

    private void drawFallbackTintAndRim(Canvas canvas, float w, float h, float rPx) {
        final int washA = Math.round(Math.min(0.45f, props.baseTintAlpha() + 0.14f) * 255f);
        fillPaint.setColor(Color.argb(washA, 246, 249, 255));
        canvas.drawPath(clipPath, fillPaint);
        final int tintRgba = props.effectiveTintRgba();
        if (tintRgba != 0) {
            fillPaint.setColor(Rgba.toArgb(tintRgba));
            canvas.drawPath(clipPath, fillPaint);
        }
        final float spec = props.resolvedSpecular();
        if (spec > 0.01f) {
            rimPaint.setStrokeWidth(1.25f * density);
            rimPaint.setShader(new LinearGradient(
                    0f, 0f, w, h,
                    new int[] {
                            Color.argb(Math.round(Math.min(0.92f, 0.70f * spec) * 255f), 255, 255, 255),
                            Color.argb(Math.round(0.14f * spec * 255f), 255, 255, 255),
                            Color.argb(Math.round(Math.min(0.75f, 0.45f * spec) * 255f), 255, 255, 255),
                    },
                    new float[] {0f, 0.48f, 1f},
                    Shader.TileMode.CLAMP));
            canvas.drawRoundRect(0.75f, 0.75f, w - 0.75f, h - 0.75f,
                    Math.max(0f, rPx - 0.75f), Math.max(0f, rPx - 0.75f), rimPaint);
        }
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (props != null && props.hasEffect() && Build.VERSION.SDK_INT >= 31) {
            attachScrollObserver();
            markPyramidAndSelfDirty();
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        super.onDetachedFromWindow();
        detachScrollObserver();
    }
}
