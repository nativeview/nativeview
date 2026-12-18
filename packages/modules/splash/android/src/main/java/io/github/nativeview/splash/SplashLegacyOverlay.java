package io.github.nativeview.splash;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.AnimatorSet;
import android.animation.ObjectAnimator;
import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Color;
import android.graphics.drawable.Drawable;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewParent;
import android.view.animation.DecelerateInterpolator;
import android.widget.FrameLayout;
import android.widget.ImageView;

import io.github.nativeview.splash.generated.NvSplashPolicy;

/**
 * Shared exit-animation builder (Fade / ScaleFade) and API 24–30 fallback {@link FrameLayout}
 * overlay mounting helper for {@link NativeSplashHost}. Pure Android SDK, zero AndroidX.
 */
final class SplashLegacyOverlay {
    static final String DRAWABLE_ICON_NAME = "nv_splash_icon";

    final FrameLayout root;
    final ImageView iconView;

    private SplashLegacyOverlay(FrameLayout root, ImageView iconView) {
        this.root = root;
        this.iconView = iconView;
    }

    static SplashLegacyOverlay mount(Activity activity, SplashConfig config) {
        final ViewGroup container = resolveOverlayContainer(activity);
        if (container == null) return null;

        final FrameLayout overlay = new FrameLayout(activity);
        overlay.setClickable(true);
        overlay.setFocusable(true);
        overlay.setBackgroundColor(resolveBackgroundColor(activity, config));

        final ImageView iconView = buildFallbackIconView(activity);
        if (iconView != null) {
            // `nv_splash_icon` is pre-rasterized at density-matched size with Android 12+ safe-zone
            // padding matching `nv_splash_layer.xml`; use WRAP_CONTENT to prevent 2.4x double-shrinking.
            overlay.addView(
                    iconView,
                    new FrameLayout.LayoutParams(
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            ViewGroup.LayoutParams.WRAP_CONTENT,
                            Gravity.CENTER));
        }

        container.addView(
                overlay,
                new ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT));
        overlay.bringToFront();
        return new SplashLegacyOverlay(overlay, iconView);
    }

    static void removeFromParent(View view) {
        if (view == null) return;
        final ViewParent parent = view.getParent();
        if (parent instanceof ViewGroup) {
            ((ViewGroup) parent).removeView(view);
        }
    }

    static Animator startExitAnimation(
            View fadeTarget,
            View scaleTarget,
            int kind,
            int durationMs,
            int scaleX1000,
            Runnable onDone) {
        final ObjectAnimator alpha = ObjectAnimator.ofFloat(fadeTarget, View.ALPHA, 1f, 0f);
        alpha.setDuration(durationMs);
        alpha.setInterpolator(new DecelerateInterpolator());

        final Animator animator;
        if (kind == NativeSplashHost.EXIT_SCALE_FADE) {
            final float scale = scaleX1000 / (float) NvSplashPolicy.EXIT_SCALE_IDENTITY_X1000;
            final ObjectAnimator sx = ObjectAnimator.ofFloat(scaleTarget, View.SCALE_X, 1f, scale);
            final ObjectAnimator sy = ObjectAnimator.ofFloat(scaleTarget, View.SCALE_Y, 1f, scale);
            sx.setDuration(durationMs);
            sy.setDuration(durationMs);
            sx.setInterpolator(new DecelerateInterpolator());
            sy.setInterpolator(new DecelerateInterpolator());
            final AnimatorSet set = new AnimatorSet();
            set.playTogether(alpha, sx, sy);
            animator = set;
        } else {
            animator = alpha;
        }

        animator.addListener(new AnimatorListenerAdapter() {
            private boolean completed;

            private void completeOnce() {
                if (completed) return;
                completed = true;
                onDone.run();
            }

            @Override
            public void onAnimationEnd(Animator animation) {
                completeOnce();
            }

            @Override
            public void onAnimationCancel(Animator animation) {
                completeOnce();
            }
        });
        animator.start();
        return animator;
    }

    private static ViewGroup resolveOverlayContainer(Activity activity) {
        if (activity.getWindow() != null) {
            final View decor = activity.getWindow().getDecorView();
            if (decor instanceof ViewGroup) return (ViewGroup) decor;
        }
        final View content = activity.findViewById(android.R.id.content);
        return content instanceof ViewGroup ? (ViewGroup) content : null;
    }

    static int resolveBackgroundColor(Activity activity, SplashConfig config) {
        final int uiMode = activity.getResources().getConfiguration().uiMode;
        final boolean isDark =
                (uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        final String chosen =
                (isDark && config.darkBackgroundHex != null && !config.darkBackgroundHex.isEmpty())
                        ? config.darkBackgroundHex
                        : config.backgroundHex;
        if (chosen != null && !chosen.trim().isEmpty()) {
            try {
                return Color.parseColor(chosen.trim());
            } catch (IllegalArgumentException ignored) {
                // Fall through to default background color.
            }
        }
        return isDark ? Color.rgb(15, 23, 42) : Color.WHITE;
    }

    private static ImageView buildFallbackIconView(Activity activity) {
        final int resId = activity.getResources().getIdentifier(
                DRAWABLE_ICON_NAME, "drawable", activity.getPackageName());
        if (resId == 0) return null;
        final Drawable drawable = activity.getResources().getDrawable(resId, activity.getTheme());
        if (drawable == null) return null;
        final ImageView iv = new ImageView(activity);
        iv.setScaleType(ImageView.ScaleType.FIT_CENTER);
        iv.setImageDrawable(drawable);
        return iv;
    }
}
