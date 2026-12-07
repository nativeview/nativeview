package io.github.nativeview.modules.slider;

import android.content.Context;
import android.os.Build;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;
import android.widget.SeekBar;

/**
 * Vertical-capable host container for {@link SeekBar}: measures and lays out its child
 * {@code SeekBar} at swapped landscape dimensions {@code (height × width)} centered inside the
 * portrait {@code (width × height)} box, rotates it {@code -90°} around its center, forces LTR so
 * RTL host locales never invert bottom=min/top=max, and maps full-span vertical touches cleanly.
 */
final class SliderHostView extends FrameLayout {
    private final SeekBar seekBar;

    SliderHostView(Context context, SeekBar seekBar) {
        super(context);
        this.seekBar = seekBar;
        setClipChildren(false);
        setClipToPadding(false);
        seekBar.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
        addView(seekBar);
    }

    SeekBar seekBar() {
        return seekBar;
    }

    void resetToHorizontal() {
        seekBar.setRotation(0f);
        if (Build.VERSION.SDK_INT >= 28) {
            seekBar.resetPivot();
        } else {
            seekBar.setPivotX(0f);
            seekBar.setPivotY(0f);
        }
    }

    @Override
    protected void onMeasure(int widthMeasureSpec, int heightMeasureSpec) {
        final int w = MeasureSpec.getSize(widthMeasureSpec);
        final int h = MeasureSpec.getSize(heightMeasureSpec);
        seekBar.measure(
                MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY));
        setMeasuredDimension(w, h);
    }

    @Override
    protected void onLayout(boolean changed, int l, int t, int r, int b) {
        final int w = r - l;
        final int h = b - t;
        final int childLeft = (w - h) / 2;
        final int childTop = (h - w) / 2;
        seekBar.layout(childLeft, childTop, childLeft + h, childTop + w);
        seekBar.setPivotX(h * 0.5f);
        seekBar.setPivotY(w * 0.5f);
        seekBar.setRotation(-90f);
        if (seekBar.getLayoutDirection() != View.LAYOUT_DIRECTION_LTR) {
            seekBar.setLayoutDirection(View.LAYOUT_DIRECTION_LTR);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent ev) {
        if (!isEnabled() || !seekBar.isEnabled()) {
            return false;
        }
        final int h = getHeight();
        if (h <= 0) {
            return false;
        }
        final MotionEvent mapped = MotionEvent.obtain(ev);
        try {
            // Map portrait (x in [0..w], y in [0..h]) -> horizontal SeekBar (x' = h - y, y' = x)
            // so bottom (y = h) maps to 0 (min) and top (y = 0) maps to h (max).
            mapped.setLocation(h - ev.getY(), ev.getX());
            return seekBar.dispatchTouchEvent(mapped);
        } finally {
            mapped.recycle();
        }
    }

    @Override
    public void setEnabled(boolean enabled) {
        super.setEnabled(enabled);
        if (seekBar.isEnabled() != enabled) {
            seekBar.setEnabled(enabled);
        }
    }

    @Override
    public void setContentDescription(CharSequence contentDescription) {
        super.setContentDescription(contentDescription);
        seekBar.setContentDescription(contentDescription);
    }
}
