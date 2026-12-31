package io.github.nativeview.modules.segmented_control;

import android.content.Context;
import android.graphics.Typeface;
import android.os.Looper;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables;

/**
 * Builds the {@code nv.segmented_control} row and its segment buttons (shared by the realized
 * control and the measuring probe) and measures a cached probe of them, so the leaf measurer
 * reports the size the toolkit draws.
 */
final class SegmentRow {
    private LinearLayout row;

    /** The track: a centered horizontal row inset by the policy inner inset, at least the policy height. */
    static LinearLayout newRow(Context context, float density) {
        final LinearLayout row = new LinearLayout(context);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        row.setClipToPadding(false);
        row.setFocusableInTouchMode(false);
        applyMetrics(row, density);
        return row;
    }

    /** The row's density-dependent metrics: inner inset padding and the policy minimum height. */
    static void applyMetrics(LinearLayout row, float density) {
        final int insetPx = Math.max(0, Math.round(SegmentedControlModel.innerInsetDp() * density));
        row.setPadding(insetPx, insetPx, insetPx, insetPx);
        row.setMinimumHeight(Math.round(SegmentedControlModel.defaultHeightDp() * density));
    }

    /** One chrome-free single-line segment button filling an equal share of its row. */
    static Button newButton(Context context) {
        final Button btn = new Button(context);
        btn.setAllCaps(false);
        btn.setIncludeFontPadding(false);
        btn.setStateListAnimator(null);
        btn.setGravity(Gravity.CENTER);
        btn.setMaxLines(1);
        btn.setEllipsize(TextUtils.TruncateAt.END);
        btn.setMinWidth(0);
        btn.setMinimumWidth(0);
        btn.setMinHeight(0);
        btn.setMinimumHeight(0);
        btn.setFocusableInTouchMode(false);
        return btn;
    }

    /** Equal-share layout params of a segment button in its row. */
    static LinearLayout.LayoutParams buttonLayout() {
        return new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT, 1f);
    }

    /** Styles a segment's label: text, horizontal padding, size, and the bold selected weight. */
    static void styleButton(Button btn, String label, float fontSizeSp, boolean selected, float density) {
        if (!label.contentEquals(btn.getText())) btn.setText(label);
        final int padXPx = Math.max(0, Math.round(SegmentedControlModel.segmentPaddingXDp() * 0.5f * density));
        btn.setPadding(padXPx, 0, padXPx, 0);
        btn.setTextSize(TypedValue.COMPLEX_UNIT_DIP, fontSizeSp);
        btn.setTypeface(selected ? Typeface.DEFAULT_BOLD : Typeface.DEFAULT);
    }

    /**
     * Writes the natural border-box {@code [width, height, minWidth]} (logical dp) of the row
     * holding every {@code sizing_labels} line in equal segments (each at least the policy minimum
     * segment width, sized for its bold selected weight). UI thread with a {@code Context} only;
     * {@code false} elsewhere.
     */
    boolean measure(Context context, LeafMeasure.Input in, float[] outBox) {
        if (context == null || Looper.myLooper() != Looper.getMainLooper()) return false;
        // The probe draws in the Context's pixels: convert with its own display density.
        final float density = Math.max(context.getResources().getDisplayMetrics().density, 0.01f);
        if (row == null || row.getContext() != context) row = newRow(context, density);
        applyMetrics(row, density);
        final String lines = LeafMeasure.rowStr(
                in.rowWords, in.textSlab, NvSegmentedControlTables.SegmentedControl.SIZING_LABELS);
        final String[] labels = lines.isEmpty() ? new String[0] : lines.split("\n", -1);
        final int count = Math.min(labels.length, SegmentedControlModel.MAX_SEGMENTS);
        while (row.getChildCount() > Math.max(count, 1)) row.removeViewAt(row.getChildCount() - 1);
        while (row.getChildCount() < Math.max(count, 1)) row.addView(newButton(context), buttonLayout());
        final float fontSize = SegmentedControlModel.measureFontSizeDp(in);
        for (int i = 0; i < row.getChildCount(); i++) {
            styleButton((Button) row.getChildAt(i), i < count ? labels[i] : "", fontSize, true, density);
        }
        final int unspecified = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        row.measure(unspecified, unspecified);
        int segW = 0;
        for (int i = 0; i < row.getChildCount(); i++) {
            segW = Math.max(segW, row.getChildAt(i).getMeasuredWidth());
        }
        final float minSegW = SegmentedControlModel.minSegmentWidthDp();
        final float insetX = (row.getPaddingLeft() + row.getPaddingRight()) / density;
        final int n = Math.max(count, 1);
        outBox[0] = n * Math.max(segW / density, minSegW) + insetX;
        outBox[1] = row.getMeasuredHeight() / density;
        outBox[2] = n * minSegW + insetX;
        return true;
    }
}
