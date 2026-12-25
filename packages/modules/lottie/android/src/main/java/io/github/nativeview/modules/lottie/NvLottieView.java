package io.github.nativeview.modules.lottie;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.DashPathEffect;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.PorterDuff;
import android.graphics.PorterDuffXfermode;
import android.graphics.RadialGradient;
import android.graphics.Shader;
import android.os.Build;
import android.provider.Settings;
import android.util.AttributeSet;
import android.view.Choreographer;
import android.view.View;

import java.nio.ByteBuffer;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.modules.lottie.generated.NvLottieFormatPolicy;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/**
 * Standalone Android View rendering {@code nv.lottie} ({@code NVLT} v2) directly onto
 * {@link Canvas} with on-demand {@link Choreographer} ticks (0 Hz at rest when paused, scrubbed,
 * finished, or reduced motion).
 */
public final class NvLottieView extends View {
    private final LottiePlayback playback = new LottiePlayback();
    private final LottiePlayback.Header header = new LottiePlayback.Header();
    private final LottieEvaluator evaluator = new LottieEvaluator();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint matteInPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint matteOutPaint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path scratchPath = new Path();
    private final Matrix scratchMatrix = new Matrix();
    private final float[] fit6 = new float[6];
    private final float[] mat9 = new float[9];
    private final int[][] stopColorCache = new int[NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS + 1][];
    private final long[][] stopColorLongCache = new long[NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS + 1][];
    private final float[][] stopPosCache = new float[NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS + 1][];
    private final float[][] dashCache = new float[NvLottieFormatPolicy.LOTTIE_MAX_DASH_ITEMS * 2 + 1][];

    private int nodeId = 0;
    private FrameHost host;
    private Runnable onCompleteListener;
    private int[] words;
    private int[] slotWords;
    private boolean hasAsset = false;
    private int lastResId = 0;
    private int lastSlotsId = 0;
    private LottieProps props = LottieProps.DEFAULTS;
    private boolean hasPrimaryColor = false;
    private int primaryColorRgba = 0;
    private boolean hasStandaloneTint = false;
    private int standaloneTintRgba = 0;
    private boolean sceneDriven = false;
    private boolean sceneMirrorX = false;
    private boolean standaloneMirrorX = false;
    private boolean choreographerScheduled = false;
    private long lastFrameNanos = 0L;

    private final Choreographer.FrameCallback frameCallback = new Choreographer.FrameCallback() {
        @Override
        public void doFrame(long frameTimeNanos) {
            choreographerScheduled = false;
            stepFrame(frameTimeNanos);
        }
    };

    public NvLottieView(Context context) {
        super(context);
        init();
    }

    public NvLottieView(Context context, AttributeSet attrs) {
        super(context, attrs);
        init();
    }

    public NvLottieView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        init();
    }

    private void init() {
        setWillNotDraw(false);
        setClickable(false);
        setFocusable(false);
        matteInPaint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_IN));
        matteOutPaint.setXfermode(new PorterDuffXfermode(PorterDuff.Mode.DST_OUT));
    }

    private boolean isSystemReducedMotion() {
        try {
            final float scale = Settings.Global.getFloat(
                    getContext().getContentResolver(),
                    Settings.Global.ANIMATOR_DURATION_SCALE,
                    1f);
            return scale == 0f;
        } catch (Throwable ignored) {
            return false;
        }
    }

    /** Sets compiled canonical {@code nv.res.lottie} asset bytes for standalone playback. */
    public void setAsset(byte[] assetBytes) {
        setAsset(assetBytes != null ? ByteBuffer.wrap(assetBytes) : null);
    }

    /** Sets compiled canonical {@code nv.res.lottie} asset bytes from a {@link ByteBuffer}. */
    public void setAsset(ByteBuffer assetBytes) {
        sceneDriven = false;
        lastResId = 0;
        if (assetBytes == null) {
            clearAsset();
            return;
        }
        decodeAssetBuffer(assetBytes);
        syncPlaybackAndInvalidate();
    }

    /** Sets canonical {@code NVLS} v1 property slot overrides for standalone playback. */
    public void setSlotOverrides(byte[] slotBytes) {
        setSlotOverrides(slotBytes != null ? ByteBuffer.wrap(slotBytes) : null);
    }

    /** Sets canonical {@code NVLS} v1 property slot overrides from a {@link ByteBuffer}. */
    public void setSlotOverrides(ByteBuffer slotBytes) {
        lastSlotsId = 0;
        slotWords = slotBytes != null ? LottiePlayback.decodeSlotWords(slotBytes) : null;
        syncPlaybackAndInvalidate();
    }

    /** Sets an explicit RGBA8888 tint overriding the {@code "color.primary"} slot. */
    public void setTintRgba(int rgba) {
        hasStandaloneTint = true;
        standaloneTintRgba = rgba;
        syncPlaybackAndInvalidate();
    }

    /** Clears any standalone tint set via {@link #setTintRgba(int)}. */
    public void clearTint() {
        hasStandaloneTint = false;
        standaloneTintRgba = 0;
        syncPlaybackAndInvalidate();
    }

    /** Forces horizontal mirroring for standalone usage (in addition to RTL directional flag). */
    public void setMirrorX(boolean mirrorX) {
        standaloneMirrorX = mirrorX;
        syncPlaybackAndInvalidate();
    }

    /** Looks up a named marker in the loaded asset, returning {@code [startFrame, endFrame]} or {@code null}. */
    public float[] findMarker(String name) {
        return hasAsset ? LottiePlayback.findMarker(words, header, name) : null;
    }

    /** Constrains playback to the named marker range and restarts playback; returns {@code true} if found. */
    public boolean playMarker(String name) {
        final float[] range = findMarker(name);
        if (range == null) return false;
        props = props.withSegment(range[0], range[1], true, props.playSeq + 1);
        syncPlaybackAndInvalidate();
        return true;
    }

    /** Updates playback, fit, loop, segment, tint, and flag properties for standalone usage. */
    public void setProps(LottieProps props) {
        sceneDriven = false;
        this.props = props != null ? props : LottieProps.DEFAULTS;
        syncPlaybackAndInvalidate();
    }

    /** Registers a standalone completion callback fired when a {@code ONCE} animation finishes. */
    public void setOnCompleteListener(Runnable listener) {
        this.onCompleteListener = listener;
    }

    /** Returns {@code true} when a valid {@code nv.res.lottie} asset is loaded. */
    public boolean hasAsset() {
        return hasAsset;
    }

    /** Returns the current evaluated composition frame. */
    public float getCurrentFrame() {
        return playback.frame;
    }

    /** Returns {@code true} when playback is actively advancing frames. */
    public boolean isPlaying() {
        return playback.active;
    }

    /** Thin NativeView scene adapter entry point (v1 compatibility overload). */
    public void applyProps(int nodeId, FrameHost host, LottieProps next, ByteBuffer assetBytes, boolean forceResource) {
        final LottieProps safe = next != null ? next : LottieProps.DEFAULTS;
        applyProps(nodeId, host, safe, assetBytes, forceResource, null, false, safe.hasTint, safe.tintRgba, false);
    }

    /** Thin NativeView scene adapter entry point with v2 slots, primary color, and RTL mirroring. */
    public void applyProps(
            int nodeId,
            FrameHost host,
            LottieProps next,
            ByteBuffer assetBytes,
            boolean forceResource,
            ByteBuffer slotsBytes,
            boolean forceSlots,
            boolean hasPrimaryColor,
            int primaryColorRgba,
            boolean mirrorX) {
        this.sceneDriven = true;
        this.nodeId = nodeId;
        this.host = host;
        this.props = next != null ? next : LottieProps.DEFAULTS;
        this.hasPrimaryColor = hasPrimaryColor;
        this.primaryColorRgba = primaryColorRgba;
        this.sceneMirrorX = mirrorX;
        if (this.props.assetId == 0) {
            clearAsset();
            return;
        }
        if (forceResource || lastResId != this.props.assetId || !hasAsset) {
            lastResId = this.props.assetId;
            decodeAssetBuffer(assetBytes);
        }
        if (this.props.slotsId == 0) {
            lastSlotsId = 0;
            slotWords = null;
        } else if (forceSlots || lastSlotsId != this.props.slotsId) {
            lastSlotsId = this.props.slotsId;
            slotWords = slotsBytes != null ? LottiePlayback.decodeSlotWords(slotsBytes) : null;
        }
        syncPlaybackAndInvalidate();
    }

    public void detach() {
        stopChoreographer();
        host = null;
        nodeId = 0;
    }

    private void clearAsset() {
        words = null;
        hasAsset = false;
        lastResId = 0;
        stopChoreographer();
        invalidate();
    }

    private void decodeAssetBuffer(ByteBuffer assetBytes) {
        final int[] decoded = LottiePlayback.decodeWords(assetBytes);
        if (decoded != null && LottiePlayback.parseHeader(decoded, header)) {
            words = decoded;
            hasAsset = true;
        } else {
            words = null;
            hasAsset = false;
        }
    }

    private boolean effectiveHasPrimary() {
        if (sceneDriven) return hasPrimaryColor;
        return hasStandaloneTint || (props != null && props.hasTint);
    }

    private int effectivePrimaryRgba() {
        if (sceneDriven) return primaryColorRgba;
        return hasStandaloneTint ? standaloneTintRgba : (props != null ? props.tintRgba : 0);
    }

    private boolean effectiveMirrorX() {
        if (sceneDriven) return sceneMirrorX;
        return standaloneMirrorX
                || (props != null
                        && props.isMirrorDirectional()
                        && getLayoutDirection() == LAYOUT_DIRECTION_RTL);
    }

    private void evaluateCurrentFrame() {
        evaluator.evaluateFrame(
                words,
                header,
                playback.frame,
                slotWords,
                effectiveHasPrimary(),
                effectivePrimaryRgba(),
                effectiveMirrorX());
    }

    private void syncPlaybackAndInvalidate() {
        if (!hasAsset || props == null) {
            stopChoreographer();
            invalidate();
            return;
        }
        final boolean rm = isSystemReducedMotion();
        playback.step(props, header, 0f, rm);
        evaluateCurrentFrame();
        invalidate();
        if (playback.active && isAttachedToWindow()) {
            scheduleNextFrame();
        } else {
            stopChoreographer();
        }
    }

    void stepFrame(long frameTimeNanos) {
        if (!hasAsset || props == null) return;
        final float dtSec = lastFrameNanos == 0L
                ? (1f / 60f)
                : Math.max(0f, (frameTimeNanos - lastFrameNanos) * 1e-9f);
        lastFrameNanos = frameTimeNanos;
        playback.step(props, header, dtSec, isSystemReducedMotion());
        evaluateCurrentFrame();
        if (playback.justCompleted) {
            dispatchComplete();
        }
        invalidate();
        if (hasAsset && playback.active && isAttachedToWindow()) {
            scheduleNextFrame();
        } else {
            lastFrameNanos = 0L;
        }
    }

    private void dispatchComplete() {
        final Runnable listener = onCompleteListener;
        if (listener != null) {
            listener.run();
        }
        final FrameHost h = host;
        final int id = nodeId;
        if (h != null && id != 0) {
            final long nowUs = System.nanoTime() / 1000L;
            h.send(r -> r.tableEvent(
                    NvLottieTables.Lottie.KEY,
                    NvLottieTables.Lottie.Event.COMPLETE,
                    id,
                    nowUs,
                    0, 0, 0, 0, 0, 0, 0, null));
        }
    }

    private void scheduleNextFrame() {
        if (choreographerScheduled) return;
        choreographerScheduled = true;
        Choreographer.getInstance().postFrameCallback(frameCallback);
    }

    private void stopChoreographer() {
        if (choreographerScheduled) {
            Choreographer.getInstance().removeFrameCallback(frameCallback);
            choreographerScheduled = false;
        }
        lastFrameNanos = 0L;
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        if (hasAsset && props != null && playback.wantsTick(props, header, isSystemReducedMotion())) {
            scheduleNextFrame();
        }
    }

    @Override
    public void onRtlPropertiesChanged(int layoutDirection) {
        super.onRtlPropertiesChanged(layoutDirection);
        if (!sceneDriven && hasAsset && props != null && props.isMirrorDirectional()) {
            evaluateCurrentFrame();
            invalidate();
        }
    }

    @Override
    protected void onDetachedFromWindow() {
        stopChoreographer();
        super.onDetachedFromWindow();
    }

    private Shader buildGradientShader(int cmdIndex) {
        final int s = evaluator.cmdStopStart[cmdIndex];
        final int e = evaluator.cmdStopEnd[cmdIndex];
        final int count = Math.min(e - s, NvLottieFormatPolicy.LOTTIE_MAX_GRADIENT_STOPS);
        if (count < 2) return null;
        int[] colors = stopColorCache[count];
        float[] pos = stopPosCache[count];
        if (colors == null) {
            colors = new int[count];
            pos = new float[count];
            stopColorCache[count] = colors;
            stopPosCache[count] = pos;
        }
        System.arraycopy(evaluator.gradStopArgb, s, colors, 0, count);
        System.arraycopy(evaluator.gradStopOffset, s, pos, 0, count);

        final float x0 = evaluator.cmdGradX0[cmdIndex];
        final float y0 = evaluator.cmdGradY0[cmdIndex];
        final float x1 = evaluator.cmdGradX1[cmdIndex];
        final float y1 = evaluator.cmdGradY1[cmdIndex];
        if (!evaluator.cmdGradRadial[cmdIndex]) {
            final boolean degen = Math.hypot(x1 - x0, y1 - y0) <= 1e-4f;
            return new LinearGradient(x0, y0, degen ? (x0 + 1f) : x1, degen ? y0 : y1, colors, pos, Shader.TileMode.CLAMP);
        }
        final float radius = Math.max((float) Math.hypot(x1 - x0, y1 - y0), 1e-4f);
        final float fx = evaluator.cmdGradFx[cmdIndex];
        final float fy = evaluator.cmdGradFy[cmdIndex];
        if (Build.VERSION.SDK_INT >= 31 && Math.hypot(fx - x0, fy - y0) > 1e-4f) {
            long[] longColors = stopColorLongCache[count];
            if (longColors == null) {
                longColors = new long[count];
                stopColorLongCache[count] = longColors;
            }
            for (int i = 0; i < count; i++) {
                longColors[i] = Color.pack(colors[i]);
            }
            return new RadialGradient(fx, fy, 0f, x0, y0, radius, longColors, pos, Shader.TileMode.CLAMP);
        }
        return new RadialGradient(x0, y0, radius, colors, pos, Shader.TileMode.CLAMP);
    }

    private void configureStroke(int i) {
        paint.setStyle(Paint.Style.STROKE);
        paint.setStrokeWidth(evaluator.cmdStrokeWidth[i]);
        final byte cap = evaluator.cmdCap[i];
        paint.setStrokeCap(cap == 0 ? Paint.Cap.BUTT : (cap == 2 ? Paint.Cap.SQUARE : Paint.Cap.ROUND));
        final byte join = evaluator.cmdJoin[i];
        paint.setStrokeJoin(join == 0 ? Paint.Join.MITER : (join == 2 ? Paint.Join.BEVEL : Paint.Join.ROUND));
        paint.setStrokeMiter(evaluator.cmdMiter[i]);
        final int ds = evaluator.cmdDashStart[i];
        final int de = evaluator.cmdDashEnd[i];
        final int dLen = de - ds;
        if (dLen >= 2) {
            float[] intervals;
            if (dLen < dashCache.length) {
                intervals = dashCache[dLen];
                if (intervals == null) {
                    intervals = new float[dLen];
                    dashCache[dLen] = intervals;
                }
            } else {
                intervals = new float[dLen];
            }
            System.arraycopy(evaluator.dashFloats, ds, intervals, 0, dLen);
            paint.setPathEffect(new DashPathEffect(intervals, evaluator.cmdDashOffset[i]));
        } else {
            paint.setPathEffect(null);
        }
    }

    @Override
    protected void onDraw(Canvas canvas) {
        if (!hasAsset || props == null || evaluator.cmdCount == 0) return;
        final float w = getWidth();
        final float h = getHeight();
        if (w <= 0f || h <= 0f) return;

        LottieGeometry.computeFit(header.width, header.height, w, h, props.fit, fit6);
        mat9[0] = fit6[0]; mat9[1] = fit6[2]; mat9[2] = fit6[4];
        mat9[3] = fit6[1]; mat9[4] = fit6[3]; mat9[5] = fit6[5];
        mat9[6] = 0f;      mat9[7] = 0f;      mat9[8] = 1f;
        scratchMatrix.setValues(mat9);

        canvas.save();
        canvas.clipRect(0f, 0f, w, h);
        canvas.concat(scratchMatrix);

        final LottieGeometry.PathBuf pb = evaluator.pathCmds;
        int openMatteLayers = 0;

        for (int i = 0; i < evaluator.cmdCount; i++) {
            final byte kind = evaluator.cmdKind[i];
            if (kind == LottieEvaluator.CMD_BEGIN_MATTE) {
                canvas.saveLayer(0f, 0f, header.width, header.height, null);
                openMatteLayers++;
                continue;
            }
            if (kind == LottieEvaluator.CMD_BEGIN_MATTE_MASK) {
                canvas.saveLayer(
                        0f,
                        0f,
                        header.width,
                        header.height,
                        evaluator.cmdMatteInverted[i] ? matteOutPaint : matteInPaint);
                openMatteLayers++;
                continue;
            }
            if (kind == LottieEvaluator.CMD_END_MATTE) {
                if (openMatteLayers >= 2) {
                    canvas.restore();
                    canvas.restore();
                    openMatteLayers -= 2;
                }
                continue;
            }

            scratchPath.rewind();
            scratchPath.setFillType(evaluator.cmdEvenOdd[i] ? Path.FillType.EVEN_ODD : Path.FillType.WINDING);
            final int s = evaluator.cmdStart[i];
            final int e = evaluator.cmdEnd[i];
            for (int k = s; k < e; k++) {
                final int o = k * 6;
                switch (pb.kinds[k]) {
                    case LottieGeometry.CMD_MOVE:
                        scratchPath.moveTo(pb.coords[o], pb.coords[o + 1]);
                        break;
                    case LottieGeometry.CMD_LINE:
                        scratchPath.lineTo(pb.coords[o], pb.coords[o + 1]);
                        break;
                    case LottieGeometry.CMD_CUBIC:
                        scratchPath.cubicTo(
                                pb.coords[o], pb.coords[o + 1],
                                pb.coords[o + 2], pb.coords[o + 3],
                                pb.coords[o + 4], pb.coords[o + 5]);
                        break;
                    case LottieGeometry.CMD_CLOSE:
                        scratchPath.close();
                        break;
                    default:
                        break;
                }
            }

            if (kind == LottieEvaluator.CMD_FILL) {
                paint.setShader(null);
                paint.setPathEffect(null);
                paint.setColor(evaluator.cmdArgb[i]);
                paint.setStyle(Paint.Style.FILL);
                canvas.drawPath(scratchPath, paint);
            } else if (kind == LottieEvaluator.CMD_STROKE) {
                paint.setShader(null);
                paint.setColor(evaluator.cmdArgb[i]);
                configureStroke(i);
                canvas.drawPath(scratchPath, paint);
            } else if (kind == LottieEvaluator.CMD_GRAD_FILL) {
                final int sc = evaluator.cmdStopEnd[i] - evaluator.cmdStopStart[i];
                if (sc <= 0) continue;
                paint.setPathEffect(null);
                paint.setStyle(Paint.Style.FILL);
                if (sc == 1) {
                    paint.setShader(null);
                    paint.setColor(evaluator.gradStopArgb[evaluator.cmdStopStart[i]]);
                } else {
                    paint.setColor(0xFFFFFFFF);
                    paint.setShader(buildGradientShader(i));
                }
                canvas.drawPath(scratchPath, paint);
            } else if (kind == LottieEvaluator.CMD_GRAD_STROKE) {
                final int sc = evaluator.cmdStopEnd[i] - evaluator.cmdStopStart[i];
                if (sc <= 0) continue;
                if (sc == 1) {
                    paint.setShader(null);
                    paint.setColor(evaluator.gradStopArgb[evaluator.cmdStopStart[i]]);
                } else {
                    paint.setColor(0xFFFFFFFF);
                    paint.setShader(buildGradientShader(i));
                }
                configureStroke(i);
                canvas.drawPath(scratchPath, paint);
            }
        }
        while (openMatteLayers > 0) {
            canvas.restore();
            openMatteLayers--;
        }
        paint.setShader(null);
        paint.setPathEffect(null);
        canvas.restore();
    }
}
