package io.github.nativeview.modules.lottie;

import android.content.Context;
import android.graphics.Canvas;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.provider.Settings;
import android.util.AttributeSet;
import android.view.Choreographer;
import android.view.View;

import java.nio.ByteBuffer;

import io.github.nativeview.host.FrameHost;
import io.github.nativeview.modules.lottie.generated.NvLottieTables;

/**
 * Standalone Android View rendering {@code nv.lottie} directly onto {@link Canvas} with on-demand
 * {@link Choreographer} ticks (0 Hz at rest when paused, scrubbed, finished, or reduced motion).
 *
 * <p>Can be used standalone via {@link #setAsset(byte[])}, {@link #setProps(LottieProps)}, and
 * {@link #setOnCompleteListener(Runnable)}, or mounted inside a NativeView scene via
 * {@link #applyProps(int, FrameHost, LottieProps, ByteBuffer, boolean)}.
 */
public final class NvLottieView extends View {
    private final LottiePlayback playback = new LottiePlayback();
    private final LottiePlayback.Header header = new LottiePlayback.Header();
    private final LottieEvaluator evaluator = new LottieEvaluator();
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path scratchPath = new Path();
    private final Matrix scratchMatrix = new Matrix();
    private final float[] fit6 = new float[6];
    private final float[] mat9 = new float[9];

    private int nodeId = 0;
    private FrameHost host;
    private Runnable onCompleteListener;
    private int[] words;
    private boolean hasAsset = false;
    private int lastResId = 0;
    private LottieProps props = LottieProps.DEFAULTS;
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

    /**
     * Sets compiled canonical {@code nv.res.lottie} asset bytes for standalone playback.
     * Pass {@code null} to clear the current animation.
     */
    public void setAsset(byte[] assetBytes) {
        setAsset(assetBytes != null ? ByteBuffer.wrap(assetBytes) : null);
    }

    /**
     * Sets compiled canonical {@code nv.res.lottie} asset bytes from a {@link ByteBuffer}.
     * Pass {@code null} to clear the current animation.
     */
    public void setAsset(ByteBuffer assetBytes) {
        lastResId = 0;
        if (assetBytes == null) {
            clearAsset();
            return;
        }
        decodeAssetBuffer(assetBytes);
        syncPlaybackAndInvalidate();
    }

    /**
     * Updates playback, fit, loop, segment, and reduced-motion properties for standalone usage.
     * Pass {@code null} to reset to {@link LottieProps#DEFAULTS}.
     */
    public void setProps(LottieProps props) {
        this.props = props != null ? props : LottieProps.DEFAULTS;
        syncPlaybackAndInvalidate();
    }

    /**
     * Registers a standalone completion callback fired when a {@code ONCE} animation finishes.
     * Works without a {@link FrameHost} or scene node.
     */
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

    /** Thin NativeView scene adapter entry point. */
    public void applyProps(int nodeId, FrameHost host, LottieProps next, ByteBuffer assetBytes, boolean forceResource) {
        this.nodeId = nodeId;
        this.host = host;
        this.props = next != null ? next : LottieProps.DEFAULTS;
        if (this.props.assetId == 0) {
            clearAsset();
            return;
        }
        if (forceResource || lastResId != this.props.assetId || !hasAsset) {
            lastResId = this.props.assetId;
            decodeAssetBuffer(assetBytes);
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

    private void syncPlaybackAndInvalidate() {
        if (!hasAsset || props == null) {
            stopChoreographer();
            invalidate();
            return;
        }
        final boolean rm = isSystemReducedMotion();
        playback.step(props, header, 0f, rm);
        evaluator.evaluateFrame(words, header, playback.frame);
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
        evaluator.evaluateFrame(words, header, playback.frame);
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
    protected void onDetachedFromWindow() {
        stopChoreographer();
        super.onDetachedFromWindow();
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
        for (int i = 0; i < evaluator.cmdCount; i++) {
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
            paint.setColor(evaluator.cmdArgb[i]);
            if (!evaluator.cmdIsStroke[i]) {
                paint.setStyle(Paint.Style.FILL);
            } else {
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(evaluator.cmdStrokeWidth[i]);
                final byte cap = evaluator.cmdCap[i];
                paint.setStrokeCap(cap == 0 ? Paint.Cap.BUTT : (cap == 2 ? Paint.Cap.SQUARE : Paint.Cap.ROUND));
                final byte join = evaluator.cmdJoin[i];
                paint.setStrokeJoin(join == 0 ? Paint.Join.MITER : (join == 2 ? Paint.Join.BEVEL : Paint.Join.ROUND));
                paint.setStrokeMiter(evaluator.cmdMiter[i]);
            }
            canvas.drawPath(scratchPath, paint);
        }
        canvas.restore();
    }
}
