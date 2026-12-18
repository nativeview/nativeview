package io.github.nativeview.modules.select;

import android.content.Context;
import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.LayerDrawable;
import android.os.Looper;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Spinner;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.OptionList;
import io.github.nativeview.modules.select.generated.NvSelectTables;

import java.util.ArrayList;
import java.util.List;

/**
 * Builds the {@code nv.select} trigger (the realized {@link Spinner} and its chrome) and measures
 * a cached probe of it, so the leaf measurer reports the size the toolkit draws.
 */
final class TriggerProbe {
    private Spinner trigger;
    private SelectAdapter adapter;

    /**
     * A dropdown {@link Spinner} over {@code adapter}, at least the policy height: the realized
     * trigger and the measuring probe, so the measured size is the drawn size.
     */
    static Spinner newTrigger(Context context, SelectAdapter adapter, float density) {
        final Spinner spinner = new Spinner(context, Spinner.MODE_DROPDOWN);
        spinner.setAdapter(adapter);
        spinner.setMinimumHeight(Math.round(SelectModel.defaultHeightDp() * density));
        return spinner;
    }

    /** The trigger's padding-free chrome: the styled box under the trailing chevron. */
    static LayerDrawable newTriggerBackground(GradientDrawable box, ChevronDrawable chevron) {
        return new LayerDrawable(new Drawable[] {box, chevron});
    }

    /**
     * Writes the natural border-box {@code [width, height, minWidth]} (logical dp) of the trigger
     * showing each {@code sizing_labels} line, and the placeholder while unselected: the trigger's
     * own height and its widest row. UI thread with a {@code Context} only; {@code false} elsewhere.
     */
    boolean measure(Context context, LeafMeasure.Input in, float[] outBox) {
        if (context == null || Looper.myLooper() != Looper.getMainLooper()) return false;
        // The probe draws in the Context's pixels: convert with its own display density.
        final float density = Math.max(context.getResources().getDisplayMetrics().density, 0.01f);
        if (trigger == null || trigger.getContext() != context) {
            adapter = new SelectAdapter(context);
            trigger = newTrigger(context, adapter, density);
            trigger.setBackground(newTriggerBackground(new GradientDrawable(), new ChevronDrawable()));
        }
        final List<OptionList.Option> options = new ArrayList<>();
        final String lines = LeafMeasure.rowStr(in.rowWords, in.textSlab, NvSelectTables.Select.SIZING_LABELS);
        if (!lines.isEmpty()) {
            for (String label : lines.split("\n", -1)) options.add(new OptionList.Option(label, label, false));
        }
        final String placeholder = LeafMeasure.rowStr(in.rowWords, in.textSlab, NvSelectTables.Select.PLACEHOLDER);
        trigger.setMinimumHeight(Math.round(SelectModel.defaultHeightDp() * density));
        adapter.update(
                options,
                placeholder,
                SelectModel.showsPlaceholder(in, options.size()),
                0,
                0,
                SelectModel.measureFontSizeDp(in),
                Math.max(0, Math.round(SelectModel.defaultPaddingXDp() * density)),
                View.LAYOUT_DIRECTION_LTR,
                density);
        // The Spinner sizes itself around its selected row: select the first, as the realized one does.
        if (adapter.getCount() > 0) trigger.setSelection(0, false);
        final int unspecified = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED);
        trigger.measure(unspecified, unspecified);
        // Lay it out as a real pass does: that drops the Spinner's recycled row, so the next probe
        // rebinds it rather than measuring this one's stale text.
        trigger.layout(0, 0, trigger.getMeasuredWidth(), trigger.getMeasuredHeight());
        // The trigger shows one row at a time: fit the widest row the adapter can show.
        int rowW = 0;
        View row = null;
        for (int pos = 0; pos < adapter.getCount(); pos++) {
            row = adapter.getView(pos, row, trigger);
            // Detached rows need layout params to relayout on reuse, as `Spinner` gives its own.
            if (row.getLayoutParams() == null) {
                row.setLayoutParams(new ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
            }
            row.measure(unspecified, unspecified);
            rowW = Math.max(rowW, row.getMeasuredWidth());
        }
        final float minW = SelectModel.minWidthDp();
        outBox[0] = Math.max((rowW + trigger.getPaddingLeft() + trigger.getPaddingRight()) / density, minW);
        outBox[1] = trigger.getMeasuredHeight() / density;
        outBox[2] = minW;
        return true;
    }
}
