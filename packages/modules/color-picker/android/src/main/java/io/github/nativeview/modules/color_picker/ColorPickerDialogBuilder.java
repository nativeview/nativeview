package io.github.nativeview.modules.color_picker;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.graphics.Typeface;
import android.util.TypedValue;
import android.view.ContextThemeWrapper;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;

import io.github.nativeview.host.Rgba;

/**
 * Zero-AndroidX native {@link AlertDialog} builder for {@code nv.color_picker}: renders a live
 * preview swatch + hex readout, preset color swatches, and RGB(A) {@link SeekBar}s (showing Alpha
 * only when {@code supportsAlpha == true}).
 */
final class ColorPickerDialogBuilder {
    interface Listener {
        void onChange(int rgba);
        void onCommit(int rgba);
        void onDismiss(AlertDialog dialog);
    }

    private ColorPickerDialogBuilder() {}

    static AlertDialog show(
            Activity activity,
            String title,
            int initialRgba,
            boolean supportsAlpha,
            boolean dark,
            boolean rtl,
            float density,
            Listener listener) {
        final int themeRes = dark
                ? android.R.style.Theme_DeviceDefault_Dialog_Alert
                : android.R.style.Theme_DeviceDefault_Light_Dialog_Alert;
        final Context themed = new ContextThemeWrapper(activity, themeRes);
        final int pad = Math.max(8, Math.round(16f * density));
        final int textArgb = Rgba.toArgb(ColorPickerModel.textRgba(dark));
        final int borderArgb = Rgba.toArgb(ColorPickerModel.borderRgba(dark));
        final int checkerLightArgb = Rgba.toArgb(ColorPickerModel.checkerLightRgba(dark));
        final int checkerDarkArgb = Rgba.toArgb(ColorPickerModel.checkerDarkRgba(dark));
        final int layoutDir = rtl ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR;
        final int[] current = {ColorPickerModel.normalizeAlpha(initialRgba, supportsAlpha)};

        final LinearLayout root = new LinearLayout(themed);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setLayoutDirection(layoutDir);
        root.setPaddingRelative(pad, pad, pad, Math.max(4, Math.round(8f * density)));

        final LinearLayout previewRow = new LinearLayout(themed);
        previewRow.setOrientation(LinearLayout.HORIZONTAL);
        previewRow.setLayoutDirection(layoutDir);
        previewRow.setGravity(Gravity.CENTER_VERTICAL);
        final View previewView = new View(themed);
        final ColorSwatchDrawable previewDrawable = new ColorSwatchDrawable();
        previewView.setBackground(previewDrawable);
        previewRow.addView(previewView, new LinearLayout.LayoutParams(
                Math.round(52f * density), Math.round(36f * density)));

        final TextView hexText = new TextView(themed);
        hexText.setTypeface(Typeface.MONOSPACE);
        hexText.setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f);
        hexText.setTextColor(textArgb);
        hexText.setPaddingRelative(Math.round(12f * density), 0, 0, 0);
        previewRow.addView(hexText);
        root.addView(previewRow);

        final SeekBar[] bars = new SeekBar[supportsAlpha ? 4 : 3];
        final TextView[] valViews = new TextView[supportsAlpha ? 4 : 3];
        final boolean[] updatingBars = {false};

        final Runnable refreshPreview = () -> {
            final int c = current[0];
            previewDrawable.configure(
                    0, borderArgb, c, checkerLightArgb, checkerDarkArgb,
                    1f * density, 6f * density, ColorPickerModel.checkerSizeDp() * density, 0f, false);
            hexText.setText(ColorPickerModel.formatPickerHex(c, supportsAlpha));
        };

        final LinearLayout swatchGrid = new LinearLayout(themed);
        swatchGrid.setOrientation(LinearLayout.VERTICAL);
        swatchGrid.setLayoutDirection(layoutDir);
        swatchGrid.setPadding(0, Math.round(12f * density), 0, Math.round(8f * density));
        final int cols = 6;
        final int swatchSz = Math.round(34f * density);
        final int swatchGap = Math.round(8f * density);
        final int total = ColorPickerModel.PRESET_SWATCHES.length;
        for (int rowStart = 0; rowStart < total; rowStart += cols) {
            final LinearLayout swatchRow = new LinearLayout(themed);
            swatchRow.setOrientation(LinearLayout.HORIZONTAL);
            swatchRow.setLayoutDirection(layoutDir);
            final int rowEnd = Math.min(rowStart + cols, total);
            for (int c = rowStart; c < rowEnd; c++) {
                final int preset = ColorPickerModel.PRESET_SWATCHES[c];
                final Button sw = new Button(themed);
                sw.setMinWidth(0);
                sw.setMinimumWidth(0);
                sw.setMinHeight(0);
                sw.setMinimumHeight(0);
                sw.setStateListAnimator(null);
                sw.setFocusableInTouchMode(false);
                sw.setTag("nv_preset_" + c);
                sw.setContentDescription(ColorPickerModel.formatHexRgb(preset));
                final ColorSwatchDrawable sd = new ColorSwatchDrawable();
                sd.configure(
                        0, borderArgb, preset, checkerLightArgb, checkerDarkArgb,
                        1f * density, 6f * density, ColorPickerModel.checkerSizeDp() * density, 0f, false);
                sw.setBackground(sd);
                sw.setOnClickListener(v -> {
                    final int a = supportsAlpha ? Rgba.a(current[0]) : 255;
                    final int next = ColorPickerModel.normalizeAlpha(
                            ColorPickerModel.packRgba(Rgba.r(preset), Rgba.g(preset), Rgba.b(preset), a),
                            supportsAlpha);
                    if (next == current[0]) return;
                    current[0] = next;
                    updatingBars[0] = true;
                    try {
                        bars[0].setProgress(Rgba.r(current[0]));
                        bars[1].setProgress(Rgba.g(current[0]));
                        bars[2].setProgress(Rgba.b(current[0]));
                        valViews[0].setText(String.valueOf(Rgba.r(current[0])));
                        valViews[1].setText(String.valueOf(Rgba.g(current[0])));
                        valViews[2].setText(String.valueOf(Rgba.b(current[0])));
                        if (supportsAlpha) {
                            bars[3].setProgress(Rgba.a(current[0]));
                            valViews[3].setText(String.valueOf(Rgba.a(current[0])));
                        }
                    } finally {
                        updatingBars[0] = false;
                    }
                    refreshPreview.run();
                    listener.onChange(current[0]);
                });
                final LinearLayout.LayoutParams slp = new LinearLayout.LayoutParams(0, swatchSz, 1f);
                if (c + 1 < rowEnd) slp.setMarginEnd(swatchGap);
                slp.bottomMargin = swatchGap;
                swatchRow.addView(sw, slp);
            }
            swatchGrid.addView(swatchRow);
        }
        root.addView(swatchGrid);

        final String[] names = supportsAlpha ? new String[] {"R", "G", "B", "A"} : new String[] {"R", "G", "B"};
        final int[] initVals = supportsAlpha
                ? new int[] {Rgba.r(current[0]), Rgba.g(current[0]), Rgba.b(current[0]), Rgba.a(current[0])}
                : new int[] {Rgba.r(current[0]), Rgba.g(current[0]), Rgba.b(current[0])};
        final int rowPadY = Math.round(4f * density);
        for (int ch = 0; ch < names.length; ch++) {
            final int channelIdx = ch;
            final LinearLayout chRow = new LinearLayout(themed);
            chRow.setOrientation(LinearLayout.HORIZONTAL);
            chRow.setLayoutDirection(layoutDir);
            chRow.setGravity(Gravity.CENTER_VERTICAL);
            chRow.setPadding(0, rowPadY, 0, rowPadY);
            final TextView lbl = new TextView(themed);
            lbl.setText(names[ch]);
            lbl.setTextColor(textArgb);
            lbl.setMinWidth(Math.round(22f * density));
            chRow.addView(lbl);

            final SeekBar sb = new SeekBar(themed);
            sb.setMax(255);
            sb.setProgress(initVals[ch]);
            sb.setTag("nv_channel_" + names[ch]);
            sb.setFocusableInTouchMode(false);
            bars[ch] = sb;
            chRow.addView(sb, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f));

            final TextView val = new TextView(themed);
            val.setText(String.valueOf(initVals[ch]));
            val.setTextColor(textArgb);
            val.setMinWidth(Math.round(32f * density));
            val.setGravity(Gravity.END);
            valViews[ch] = val;
            chRow.addView(val);

            sb.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
                @Override
                public void onProgressChanged(SeekBar seekBar, int progress, boolean fromUser) {
                    val.setText(String.valueOf(progress));
                    if (updatingBars[0]) return;
                    final int r = channelIdx == 0 ? progress : Rgba.r(current[0]);
                    final int g = channelIdx == 1 ? progress : Rgba.g(current[0]);
                    final int b = channelIdx == 2 ? progress : Rgba.b(current[0]);
                    final int a = supportsAlpha ? (channelIdx == 3 ? progress : Rgba.a(current[0])) : 255;
                    final int next = ColorPickerModel.normalizeAlpha(
                            ColorPickerModel.packRgba(r, g, b, a), supportsAlpha);
                    if (next == current[0]) return;
                    current[0] = next;
                    refreshPreview.run();
                    listener.onChange(current[0]);
                }

                @Override public void onStartTrackingTouch(SeekBar seekBar) {}
                @Override public void onStopTrackingTouch(SeekBar seekBar) {}
            });
            root.addView(chRow);
        }

        refreshPreview.run();

        final ScrollView scroll = new ScrollView(themed);
        scroll.setLayoutDirection(layoutDir);
        scroll.addView(root);
        final AlertDialog dialog = new AlertDialog.Builder(themed)
                .setTitle(title == null || title.isEmpty() ? "Color" : title)
                .setView(scroll)
                .setNegativeButton(android.R.string.cancel, (dInterface, which) -> {})
                .setPositiveButton(android.R.string.ok, (dInterface, which) -> listener.onCommit(current[0]))
                .create();
        dialog.setOnDismissListener(dInterface -> listener.onDismiss(dialog));
        dialog.show();
        return dialog;
    }
}
