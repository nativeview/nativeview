package dev.nve.android;

/**
 * Paint layer of an {@link NveAndroidPaintComponent} inside {@link NveAndroidPaintView}.
 *
 * <ul>
 *   <li>{@link #BEFORE_BORDERS}: painted after the view's background fill, behind its border stroke
 *       and behind child views (CSS background-image / replaced-content layer).
 *   <li>{@link #FOREGROUND}: painted in {@code onDrawForeground} above child views and borders.
 * </ul>
 */
public enum NvePaintLayer {
    BEFORE_BORDERS,
    FOREGROUND
}
