package io.github.nativeview.android.internal;

import android.animation.Animator;
import android.animation.AnimatorListenerAdapter;
import android.animation.ValueAnimator;
import android.graphics.Outline;
import android.view.View;
import android.view.ViewOutlineProvider;
import android.view.animation.PathInterpolator;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SharedTransitions;
import io.github.nativeview.host.TableReader;

import java.util.HashMap;
import java.util.Map;
import java.util.function.IntFunction;

/**
 * Android Views native shared-element zoom and API 34+ predictive-back controller for
 * {@code nv.shared_transition}.
 *
 * <ul>
 *   <li>Synchronizes {@link View#setTransitionName(String)} on visible native shared-transition views.</li>
 *   <li>Runs a container-zoom entry animation on newly mounted {@code ZOOM_DESTINATION} views from
 *       their matched source thumbnail bounds (bypassed under reduced motion or disabled animators).</li>
 *   <li>Implements {@link NvBackCloseRequest.PredictiveBackListener} to scrub the active
 *       destination view interactively toward its source bounds during an Android 14+ predictive
 *       back gesture, springing cleanly back to identity if cancelled.</li>
 * </ul>
 */
public final class NvZoomTransition implements NvBackCloseRequest.PredictiveBackListener {
    private static final long ZOOM_ENTRY_DURATION_MS = 320L;
    private static final long CANCEL_SPRING_DURATION_MS = 200L;
    private static final PathInterpolator EMPHASIZED_DECELERATE = new PathInterpolator(0.05f, 0.7f, 0.1f, 1.0f);

    private final SharedTransitions.ScrubTransform scratch = new SharedTransitions.ScrubTransform();
    private final Map<Integer, String> appliedTransitionNames = new HashMap<>();
    private SharedTransitions.Snapshot lastSnapshot = SharedTransitions.Snapshot.EMPTY;
    private IntFunction<View> lastViewLookup;
    private float lastDensity = 1f;
    private boolean reducedMotion;

    private int activeDestId;
    private String activeDestTag;
    private View activeDestView;
    private ViewOutlineProvider savedOutlineProvider;
    private boolean savedClipToOutline;
    private boolean hasSavedOutline;
    private ValueAnimator activeAnimator;
    private float scrubProgress;
    private int scrubEdge;
    private boolean scrubbing;

    public void setReducedMotion(boolean reduced) {
        this.reducedMotion = reduced;
        if (reduced && activeAnimator != null) {
            activeAnimator.cancel();
            activeAnimator = null;
            resetViewTransform(activeDestView);
        }
    }

    /** Reconciles {@code nv.shared_transition} state after a frame has updated views and layout. */
    public void sync(SceneReader scene, TableReader stTable, IntFunction<View> viewOf, float density) {
        this.lastViewLookup = viewOf;
        this.lastDensity = Float.isFinite(density) && density > 0f ? density : 1f;
        final SharedTransitions.Snapshot next = SharedTransitions.extract(scene, stTable);
        this.lastSnapshot = next;

        // Clear stale transition names from views that no longer carry a native SharedTransition.
        if (!appliedTransitionNames.isEmpty()) {
            appliedTransitionNames.entrySet().removeIf(entry -> {
                final String nextTag = next.nativeTagsById.get(entry.getKey());
                if (nextTag == null) {
                    final View v = viewOf.apply(entry.getKey());
                    if (v != null && entry.getValue().equals(v.getTransitionName())) {
                        v.setTransitionName(null);
                    }
                    return true;
                }
                return false;
            });
        }
        // Apply current native transition names.
        for (Map.Entry<Integer, String> e : next.nativeTagsById.entrySet()) {
            final int nid = e.getKey();
            final String tag = e.getValue();
            final View v = viewOf.apply(nid);
            if (v != null) {
                if (!tag.equals(v.getTransitionName())) v.setTransitionName(tag);
                appliedTransitionNames.put(nid, tag);
            }
        }

        final SharedTransitions.Destination dest = next.destination;
        if (dest == null) {
            clearActiveDestination();
            return;
        }
        final View destView = viewOf.apply(dest.id);
        if (destView == null) {
            clearActiveDestination();
            return;
        }

        final boolean isNewDest = dest.id != activeDestId || !dest.tag.equals(activeDestTag);
        if (isNewDest) {
            clearActiveDestination();
            activeDestId = dest.id;
            activeDestTag = dest.tag;
            activeDestView = destView;
            if (dest.source != null && shouldAnimate()) {
                startZoomEntry(dest, destView);
            }
        } else {
            activeDestView = destView;
        }
    }

    /** Clears all active zoom state and cancels any in-flight animator (epoch reset / teardown). */
    public void clear() {
        clearActiveDestination();
        appliedTransitionNames.clear();
        lastSnapshot = SharedTransitions.Snapshot.EMPTY;
        lastViewLookup = null;
    }

    public SharedTransitions.Snapshot lastSnapshot() {
        return lastSnapshot;
    }

    public boolean isScrubbing() {
        return scrubbing;
    }

    @Override public void onBackStarted(int swipeEdge) {
        if (lastSnapshot.destination == null || activeDestView == null) return;
        cancelAnimator();
        scrubbing = true;
        scrubEdge = swipeEdge;
        scrubProgress = 0f;
    }

    @Override public void onBackProgressed(float progress, int swipeEdge, float touchX, float touchY) {
        final SharedTransitions.Destination dest = lastSnapshot.destination;
        final View v = resolveActiveDestView();
        if (dest == null || v == null) return;
        cancelAnimator();
        scrubbing = true;
        scrubEdge = swipeEdge;
        scrubProgress = Math.max(0f, Math.min(1f, Float.isFinite(progress) ? progress : 0f));
        if (reducedMotion) {
            v.setAlpha(1f - 0.12f * scrubProgress);
            return;
        }
        SharedTransitions.computePredictiveBackScrub(dest, scrubProgress, swipeEdge, scratch);
        applyScrubTransform(v, scratch);
    }

    @Override public void onBackCancelled() {
        final SharedTransitions.Destination dest = lastSnapshot.destination;
        final View v = resolveActiveDestView();
        scrubbing = false;
        if (dest == null || v == null) {
            scrubProgress = 0f;
            return;
        }
        final float fromProgress = scrubProgress;
        scrubProgress = 0f;
        if (!shouldAnimate() || fromProgress <= 0.001f) {
            resetViewTransform(v);
            return;
        }
        cancelAnimator();
        final ValueAnimator anim = ValueAnimator.ofFloat(fromProgress, 0f);
        anim.setDuration(CANCEL_SPRING_DURATION_MS);
        anim.setInterpolator(EMPHASIZED_DECELERATE);
        anim.addUpdateListener(a -> {
            final float p = (Float) a.getAnimatedValue();
            SharedTransitions.computePredictiveBackScrub(dest, p, scrubEdge, scratch);
            applyScrubTransform(v, scratch);
        });
        anim.addListener(new AnimatorListenerAdapter() {
            @Override public void onAnimationEnd(Animator animation) {
                if (activeAnimator == animation) activeAnimator = null;
                resetViewTransform(v);
            }
        });
        activeAnimator = anim;
        anim.start();
    }

    @Override public void onBackInvoked() {
        scrubbing = false;
        scrubProgress = 0f;
        cancelAnimator();
        resetViewTransform(resolveActiveDestView());
    }

    private boolean shouldAnimate() {
        return !reducedMotion && ValueAnimator.areAnimatorsEnabled();
    }

    private View resolveActiveDestView() {
        if (activeDestView != null) return activeDestView;
        if (activeDestId != 0 && lastViewLookup != null) {
            activeDestView = lastViewLookup.apply(activeDestId);
        }
        return activeDestView;
    }

    private void startZoomEntry(SharedTransitions.Destination dest, View view) {
        cancelAnimator();
        SharedTransitions.computeZoomEntry(dest, 0f, scratch);
        applyScrubTransform(view, scratch);
        final ValueAnimator anim = ValueAnimator.ofFloat(0f, 1f);
        anim.setDuration(ZOOM_ENTRY_DURATION_MS);
        anim.setInterpolator(EMPHASIZED_DECELERATE);
        anim.addUpdateListener(a -> {
            final float frac = (Float) a.getAnimatedValue();
            SharedTransitions.computeZoomEntry(dest, frac, scratch);
            applyScrubTransform(view, scratch);
        });
        anim.addListener(new AnimatorListenerAdapter() {
            @Override public void onAnimationEnd(Animator animation) {
                if (activeAnimator == animation) activeAnimator = null;
                resetViewTransform(view);
            }
        });
        activeAnimator = anim;
        anim.start();
    }

    private void applyScrubTransform(View view, SharedTransitions.ScrubTransform tf) {
        if (view == null) return;
        view.setScaleX(tf.scale);
        view.setScaleY(tf.scale);
        view.setTranslationX(tf.translationXDp * lastDensity);
        view.setTranslationY(tf.translationYDp * lastDensity);
        view.setAlpha(tf.alpha);
        final float radiusPx = tf.cornerRadiusDp * lastDensity;
        if (radiusPx > 0.5f) {
            if (!hasSavedOutline) {
                savedOutlineProvider = view.getOutlineProvider();
                savedClipToOutline = view.getClipToOutline();
                hasSavedOutline = true;
            }
            view.setClipToOutline(true);
            view.setOutlineProvider(new ViewOutlineProvider() {
                @Override public void getOutline(View v, Outline outline) {
                    outline.setRoundRect(0, 0, v.getWidth(), v.getHeight(), radiusPx);
                }
            });
            view.invalidateOutline();
        } else if (hasSavedOutline) {
            restoreOutline(view);
        }
    }

    private void resetViewTransform(View view) {
        if (view != null) {
            view.setScaleX(1f);
            view.setScaleY(1f);
            view.setTranslationX(0f);
            view.setTranslationY(0f);
            view.setAlpha(1f);
            if (hasSavedOutline) restoreOutline(view);
        }
        hasSavedOutline = false;
        savedOutlineProvider = null;
    }

    private void restoreOutline(View view) {
        view.setOutlineProvider(savedOutlineProvider != null ? savedOutlineProvider : ViewOutlineProvider.BACKGROUND);
        view.setClipToOutline(savedClipToOutline);
        hasSavedOutline = false;
        savedOutlineProvider = null;
    }

    private void cancelAnimator() {
        if (activeAnimator != null) {
            final ValueAnimator anim = activeAnimator;
            activeAnimator = null;
            anim.cancel();
        }
    }

    private void clearActiveDestination() {
        cancelAnimator();
        scrubbing = false;
        scrubProgress = 0f;
        resetViewTransform(activeDestView);
        activeDestId = 0;
        activeDestTag = null;
        activeDestView = null;
    }
}
