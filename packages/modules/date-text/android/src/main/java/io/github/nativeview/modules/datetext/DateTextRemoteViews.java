package io.github.nativeview.modules.datetext;

import android.content.Context;
import android.os.SystemClock;
import android.widget.RemoteViews;
import java.util.Objects;

/**
 * Zero-AndroidX Android {@link RemoteViews} builder for {@link DateTextModel}.
 *
 * <p>Uses Android's {@code @RemoteView} {@code Chronometer} ({@code R.layout.nv_w_date_chronometer})
 * with {@link RemoteViews#setChronometer(int, long, String, boolean)} and API 24+
 * {@link RemoteViews#setChronometerCountDown(int, boolean)} for live ticking countdowns/timers, and
 * {@code TextView} ({@code R.layout.nv_w_date_text}) with XML-baked {@code android:ellipsize="end"}
 * for static, wall-clock, relative, and fallback modes (never calling non-remotable
 * {@code TextView.setEllipsize}).
 */
public final class DateTextRemoteViews {
    private DateTextRemoteViews() {}

    /** Builds a {@link RemoteViews} using the device's current wall clock and {@code elapsedRealtime()}. */
    public static RemoteViews build(Context context, DateTextModel model) {
        return build(context, model, System.currentTimeMillis(), SystemClock.elapsedRealtime(), false, 0);
    }

    /** Builds a {@link RemoteViews} using explicit clock readings (deterministic for tests & timelines). */
    public static RemoteViews build(Context context, DateTextModel model, long nowWallMs, long nowElapsedMs) {
        return build(context, model, nowWallMs, nowElapsedMs, false, 0);
    }

    /** Builds a {@link RemoteViews} with optional text ARGB color override. */
    public static RemoteViews build(
            Context context,
            DateTextModel model,
            long nowWallMs,
            long nowElapsedMs,
            boolean hasTextColor,
            int textColorArgb) {
        Objects.requireNonNull(context, "context");
        Objects.requireNonNull(model, "model");
        final DateTextModel.Presentation presentation = model.resolvePresentation(nowWallMs, nowElapsedMs);
        if (presentation.isChronometer()) {
            final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_date_chronometer);
            views.setChronometer(
                    R.id.nv_w_date_chronometer,
                    presentation.baseElapsedMs(),
                    null,
                    presentation.started());
            views.setChronometerCountDown(R.id.nv_w_date_chronometer, presentation.countDown());
            if (hasTextColor) {
                views.setTextColor(R.id.nv_w_date_chronometer, textColorArgb);
            }
            return views;
        }
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_date_text);
        views.setTextViewText(R.id.nv_w_date_text, presentation.text());
        if (hasTextColor) {
            views.setTextColor(R.id.nv_w_date_text, textColorArgb);
        }
        return views;
    }
}
