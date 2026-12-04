package io.github.nativeview.android;

/**
 * Paint layer of an {@link NvAndroidPaintComponent} inside {@link NvAndroidPaintView}.
 *
 * <ul>
 *   <li>{@link #BEFORE_BORDERS}: painted after the view's background fill, behind its border stroke
 *       and behind child views (CSS background-image / replaced-content layer).
 *   <li>{@link #FOREGROUND}: painted in {@code onDrawForeground} above child views and borders.
 * </ul>
 */
public enum NvPaintLayer {
    BEFORE_BORDERS,
    FOREGROUND
}
