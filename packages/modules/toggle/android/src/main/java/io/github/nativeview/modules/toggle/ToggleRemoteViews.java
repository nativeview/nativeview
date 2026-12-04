package io.github.nativeview.modules.toggle;

import android.app.PendingIntent;
import android.content.Context;
import android.content.res.ColorStateList;
import android.os.Build;
import android.widget.RemoteViews;
import io.github.nativeview.host.Rgba;
import java.util.Objects;

/**
 * Zero-AndroidX Android {@link RemoteViews} builder for {@link ToggleModel}.
 *
 * <p>Accepts a caller-supplied {@link PendingIntent} so this module has zero dependency on
 * {@code packages/modules/widgets}:
 * <ul>
 *   <li>API 31+: binds native {@code @RemoteView} {@code Switch} ({@code R.layout.nv_w_toggle_switch})
 *       with {@link RemoteViews#setCompoundButtonChecked(int, boolean)},
 *       {@link RemoteViews#setOnCheckedChangeResponse(int, RemoteViews.RemoteResponse)} (omitted when
 *       {@code disabled == true} or {@code toggleIntent == null}), and {@code setEnabled}.
 *   <li>API 24–30: binds clickable fallback layout ({@code R.layout.nv_w_toggle_compat}) with
 *       label + checked state indicator and {@link RemoteViews#setOnClickPendingIntent} (omitted
 *       when {@code disabled == true} or {@code toggleIntent == null}).
 * </ul>
 */
public final class ToggleRemoteViews {
    private static final int UNCHECKED_TRACK_ARGB = 0xFF8E8E93;
    private static final int UNCHECKED_STATE_TEXT_ARGB = 0xFF757575;
    private static final int CHECKED_STATE_TEXT_FALLBACK_ARGB = 0xFF007AFF;

    private ToggleRemoteViews() {}

    /** Builds a {@link RemoteViews} for {@code model} using the device's API level. */
    public static RemoteViews build(Context context, ToggleModel model, PendingIntent toggleIntent) {
        return build(context, model, toggleIntent, false, 0);
    }

    /** Builds a {@link RemoteViews} for {@code model} with optional text ARGB color override. */
    public static RemoteViews build(
            Context context,
            ToggleModel model,
            PendingIntent toggleIntent,
            boolean hasTextColor,
            int textColorArgb) {
        Objects.requireNonNull(context, "context");
        Objects.requireNonNull(model, "model");
        if (Build.VERSION.SDK_INT >= 31) {
            return buildNativeSwitch(context, model, toggleIntent, hasTextColor, textColorArgb);
        }
        return buildCompatToggle(context, model, toggleIntent, hasTextColor, textColorArgb);
    }

    private static RemoteViews buildNativeSwitch(
            Context context,
            ToggleModel model,
            PendingIntent toggleIntent,
            boolean hasTextColor,
            int textColorArgb) {
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_toggle_switch);
        views.setTextViewText(R.id.nv_w_toggle_switch, model.label());
        views.setCompoundButtonChecked(R.id.nv_w_toggle_switch, model.checked());
        views.setBoolean(R.id.nv_w_toggle_switch, "setEnabled", !model.disabled());
        if (hasTextColor) {
            views.setTextColor(R.id.nv_w_toggle_switch, textColorArgb);
        }
        if (!model.disabled() && toggleIntent != null) {
            views.setOnCheckedChangeResponse(
                    R.id.nv_w_toggle_switch,
                    RemoteViews.RemoteResponse.fromPendingIntent(toggleIntent));
        }
        if (model.hasTint()) {
            final int checkedArgb = Rgba.toArgb(model.tintRgba());
            final ColorStateList trackTint = new ColorStateList(
                    new int[][] {
                        new int[] {android.R.attr.state_checked},
                        new int[0],
                    },
                    new int[] {checkedArgb, UNCHECKED_TRACK_ARGB});
            views.setColorStateList(R.id.nv_w_toggle_switch, "setTrackTintList", trackTint);
        }
        return views;
    }

    private static RemoteViews buildCompatToggle(
            Context context,
            ToggleModel model,
            PendingIntent toggleIntent,
            boolean hasTextColor,
            int textColorArgb) {
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_toggle_compat);
        final String stateLabel = model.checked() ? "ON" : "OFF";
        final boolean enabled = !model.disabled();
        views.setTextViewText(R.id.nv_w_toggle_label, model.label());
        views.setTextViewText(R.id.nv_w_toggle_state, stateLabel);
        views.setBoolean(R.id.nv_w_toggle_compat_root, "setEnabled", enabled);
        views.setBoolean(R.id.nv_w_toggle_label, "setEnabled", enabled);
        views.setBoolean(R.id.nv_w_toggle_state, "setEnabled", enabled);
        if (hasTextColor) {
            views.setTextColor(R.id.nv_w_toggle_label, textColorArgb);
        }
        views.setContentDescription(
                R.id.nv_w_toggle_compat_root,
                model.label().isEmpty() ? stateLabel : (model.label() + ", " + stateLabel));
        if (model.checked()) {
            views.setTextColor(
                    R.id.nv_w_toggle_state,
                    model.hasTint() ? Rgba.toArgb(model.tintRgba()) : CHECKED_STATE_TEXT_FALLBACK_ARGB);
        } else {
            views.setTextColor(R.id.nv_w_toggle_state, UNCHECKED_STATE_TEXT_ARGB);
        }
        if (!model.disabled() && toggleIntent != null) {
            views.setOnClickPendingIntent(R.id.nv_w_toggle_compat_root, toggleIntent);
        }
        return views;
    }
}
