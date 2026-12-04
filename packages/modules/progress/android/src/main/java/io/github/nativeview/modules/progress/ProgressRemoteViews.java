package io.github.nativeview.modules.progress;

import android.content.Context;
import android.content.res.ColorStateList;
import android.os.Build;
import android.widget.RemoteViews;
import io.github.nativeview.host.Rgba;
import java.util.Objects;

/**
 * Zero-AndroidX Android {@link RemoteViews} builder for {@link ProgressModel}.
 *
 * <p>Binds determinate ({@code 0..1000}), indeterminate, and timer-interval progress evaluated at
 * {@code effectiveEpochS} into {@code R.layout.nv_w_progress_bar}, applying API 31+
 * {@link ColorStateList} progress/indeterminate tinting when present.
 */
public final class ProgressRemoteViews {
    /** Fixed progress scale passed to {@link RemoteViews#setProgressBar}. */
    public static final int PROGRESS_MAX = 1000;

    private ProgressRemoteViews() {}

    /** Builds a {@link RemoteViews} ({@code R.layout.nv_w_progress_bar}) evaluated at {@code effectiveEpochS}. */
    public static RemoteViews build(Context context, ProgressModel model, long effectiveEpochS) {
        Objects.requireNonNull(context, "context");
        final RemoteViews views = new RemoteViews(context.getPackageName(), R.layout.nv_w_progress_bar);
        bind(views, R.id.nv_w_progress_bar, model, effectiveEpochS);
        return views;
    }

    /** Binds {@code model} into an existing {@code ProgressBar} id on {@code views}. */
    public static void bind(RemoteViews views, int progressBarId, ProgressModel model, long effectiveEpochS) {
        Objects.requireNonNull(views, "views");
        Objects.requireNonNull(model, "model");
        final int step = model.scaledProgress(effectiveEpochS, PROGRESS_MAX);
        if (step < 0) {
            views.setProgressBar(progressBarId, PROGRESS_MAX, 0, true);
        } else {
            views.setProgressBar(progressBarId, PROGRESS_MAX, step, false);
        }
        if (model.hasTint() && Build.VERSION.SDK_INT >= 31) {
            final ColorStateList tint = ColorStateList.valueOf(Rgba.toArgb(model.tintRgba()));
            views.setColorStateList(
                    progressBarId,
                    step < 0 ? "setIndeterminateTintList" : "setProgressTintList",
                    tint);
        }
    }
}
