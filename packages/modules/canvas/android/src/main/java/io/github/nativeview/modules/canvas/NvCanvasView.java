package io.github.nativeview.modules.canvas;

import android.content.Context;
import android.graphics.Canvas;
import android.util.AttributeSet;
import android.view.View;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Standalone Android {@link View} rendering flat {@code nv.res.draw_list} bytes directly onto
 * {@link Canvas} with zero NativeView scene or controller dependency.
 */
public final class NvCanvasView extends View {
    private final NvCanvasAndroidComponent renderer = new NvCanvasAndroidComponent();
    private ByteBuffer drawList;

    public NvCanvasView(Context context) {
        super(context);
        setWillNotDraw(false);
    }

    public NvCanvasView(Context context, AttributeSet attrs) {
        super(context, attrs);
        setWillNotDraw(false);
    }

    public NvCanvasView(Context context, AttributeSet attrs, int defStyleAttr) {
        super(context, attrs, defStyleAttr);
        setWillNotDraw(false);
    }

    /** Returns a read-only view of the currently attached draw-list bytes, or {@code null}. */
    public ByteBuffer getDrawList() {
        return drawList == null ? null : drawList.asReadOnlyBuffer().order(ByteOrder.LITTLE_ENDIAN);
    }

    /** Replaces the draw-list payload from a byte array and invalidates the view. */
    public DrawList.Error setDrawList(byte[] bytes) {
        if (bytes == null || bytes.length == 0) {
            this.drawList = null;
            invalidate();
            return null;
        }
        return setDrawList(ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN));
    }

    /** Replaces the draw-list payload from a {@link ByteBuffer} and invalidates the view. */
    public DrawList.Error setDrawList(ByteBuffer buffer) {
        if (buffer == null || !buffer.hasRemaining()) {
            this.drawList = null;
            invalidate();
            return null;
        }
        final ByteBuffer slice = buffer.slice().order(ByteOrder.LITTLE_ENDIAN);
        final DrawList.Error err = DrawList.validate(slice, 0, slice.remaining());
        if (err != null) {
            this.drawList = null;
            invalidate();
            return err;
        }
        this.drawList = slice;
        invalidate();
        return null;
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        if (drawList == null) return;
        final int w = getWidth();
        final int h = getHeight();
        if (w <= 0 || h <= 0) return;
        final float density = getResources() != null && getResources().getDisplayMetrics() != null
                ? getResources().getDisplayMetrics().density
                : 1.0f;
        renderer.draw(canvas, w, h, density, drawList.duplicate().order(ByteOrder.LITTLE_ENDIAN));
    }
}
