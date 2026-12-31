package io.github.nativeview.modules.select;

import io.github.nativeview.host.OptionList;
import android.content.Context;
import android.graphics.Color;
import android.text.TextUtils;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.widget.BaseAdapter;
import android.widget.TextView;

import io.github.nativeview.host.Rgba;
import io.github.nativeview.modules.select.generated.NvSelectPolicy;

import java.util.Collections;
import java.util.List;

/** Custom Spinner adapter supporting a virtual placeholder row and disabled option rows. */
final class SelectAdapter extends BaseAdapter {
    private final Context context;
    private List<OptionList.Option> options = Collections.emptyList();
    private String placeholder = "";
    private boolean showPlaceholder = true;
    private int textArgb = Rgba.toArgb(SelectModel.defaultTextRgba());
    private int placeholderArgb = Rgba.toArgb(SelectModel.defaultPlaceholderRgba());
    private float fontSizeSp = 14f;
    private int paddingXPx = NvSelectPolicy.SELECT_PADDING_X_PX;
    private int layoutDirection = View.LAYOUT_DIRECTION_LTR;
    private float density = 1f;

    SelectAdapter(Context context) {
        this.context = context;
    }

    void update(
            List<OptionList.Option> options,
            String placeholder,
            boolean showPlaceholder,
            int textArgb,
            int placeholderArgb,
            float fontSizeSp,
            int paddingXPx,
            int layoutDirection,
            float density) {
        final boolean changed = !this.options.equals(options)
                || !this.placeholder.equals(placeholder)
                || this.showPlaceholder != showPlaceholder
                || this.textArgb != textArgb
                || this.placeholderArgb != placeholderArgb
                || Float.floatToRawIntBits(this.fontSizeSp) != Float.floatToRawIntBits(fontSizeSp)
                || this.paddingXPx != paddingXPx
                || this.layoutDirection != layoutDirection
                || Float.floatToRawIntBits(this.density) != Float.floatToRawIntBits(density);
        this.options = options;
        this.placeholder = placeholder;
        this.showPlaceholder = showPlaceholder;
        this.textArgb = textArgb;
        this.placeholderArgb = placeholderArgb;
        this.fontSizeSp = fontSizeSp;
        this.paddingXPx = paddingXPx;
        this.layoutDirection = layoutDirection;
        this.density = density;
        if (changed) {
            notifyDataSetChanged();
        }
    }

    int optionIndexAt(int position) {
        final int idx = showPlaceholder ? (position - 1) : position;
        return (idx >= 0 && idx < options.size()) ? idx : -1;
    }

    @Override
    public int getCount() {
        return options.size() + (showPlaceholder ? 1 : 0);
    }

    @Override
    public Object getItem(int position) {
        if (showPlaceholder && position == 0) return placeholder;
        final int idx = optionIndexAt(position);
        return idx >= 0 ? options.get(idx).label() : "";
    }

    @Override
    public long getItemId(int position) {
        return position;
    }

    @Override
    public boolean areAllItemsEnabled() {
        if (showPlaceholder) return false;
        for (int i = 0; i < options.size(); i++) {
            if (options.get(i).disabled()) return false;
        }
        return true;
    }

    @Override
    public boolean isEnabled(int position) {
        if (showPlaceholder && position == 0) return false;
        final int idx = optionIndexAt(position);
        return idx >= 0 && !options.get(idx).disabled();
    }

    @Override
    public View getView(int position, View convertView, ViewGroup parent) {
        final TextView tv = convertView instanceof TextView
                ? (TextView) convertView
                : createTextView(false);
        configureTextView(tv, position, false);
        return tv;
    }

    @Override
    public View getDropDownView(int position, View convertView, ViewGroup parent) {
        final TextView tv = convertView instanceof TextView
                ? (TextView) convertView
                : createTextView(true);
        configureTextView(tv, position, true);
        return tv;
    }

    private TextView createTextView(boolean dropdown) {
        final TextView tv = new TextView(context);
        tv.setSingleLine(true);
        tv.setEllipsize(TextUtils.TruncateAt.END);
        tv.setGravity(Gravity.CENTER_VERTICAL | Gravity.START);
        tv.setTextAlignment(View.TEXT_ALIGNMENT_VIEW_START);
        if (dropdown) {
            tv.setBackgroundColor(Color.TRANSPARENT);
        }
        return tv;
    }

    private void configureTextView(TextView tv, int position, boolean dropdown) {
        tv.setLayoutDirection(layoutDirection);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_DIP, fontSizeSp);
        final int padY = dropdown ? Math.max(1, Math.round(10f * density)) : 0;
        final int padEnd = dropdown
                ? paddingXPx
                : paddingXPx + Math.round((SelectModel.defaultChevronSizeDp() + SelectModel.defaultChevronGapDp()) * density);
        tv.setPaddingRelative(paddingXPx, padY, padEnd, padY);
        if (showPlaceholder && position == 0) {
            tv.setText(placeholder);
            tv.setTextColor(placeholderArgb);
            tv.setEnabled(false);
            tv.setAlpha(1f);
            return;
        }
        final int idx = optionIndexAt(position);
        if (idx >= 0) {
            final OptionList.Option opt = options.get(idx);
            tv.setText(opt.label());
            tv.setTextColor(textArgb);
            tv.setEnabled(!opt.disabled());
            tv.setAlpha(opt.disabled() ? SelectModel.DISABLED_OPACITY : 1f);
        } else {
            tv.setText("");
            tv.setTextColor(placeholderArgb);
            tv.setEnabled(false);
            tv.setAlpha(1f);
        }
    }
}
