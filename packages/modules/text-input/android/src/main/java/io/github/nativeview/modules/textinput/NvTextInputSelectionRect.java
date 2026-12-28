package io.github.nativeview.modules.textinput;

import android.text.Layout;
import android.view.View;
import android.view.ViewParent;
import android.widget.EditText;

import io.github.nativeview.android.NvAndroidViewSurface;
import io.github.nativeview.modules.textinput.generated.NvTextInputSelectionPolicy;

/**
 * Allocation-free {@code TextInputEvent.SELECTION_RECT} coordinate clipping, payload encoder,
 * generation tracker, and Android {@link EditText} layout measurer shared by Android Views and
 * Jetpack Compose.
 */
public final class NvTextInputSelectionRect {
    public static final int LIVE_QUERY_SENTINEL = (int) NvTextInputSelectionPolicy.TEXT_INPUT_RECT_QUERY_LIVE;

    private int lastQueryGen;
    private boolean hasEmitted;
    private final int[] lastEmitted = new int[6];

    public static boolean isLiveQuery(int queryStart, int queryGen) {
        return queryGen == 0
                || Integer.toUnsignedLong(queryStart) == NvTextInputSelectionPolicy.TEXT_INPUT_RECT_QUERY_LIVE;
    }

    /** Returns {@code true} when {@code queryGen} is a new non-zero explicit query not yet answered. */
    public boolean hasPendingQuery(int queryGen) {
        if (queryGen == 0) {
            lastQueryGen = 0;
            return false;
        }
        return queryGen != lastQueryGen;
    }

    /** Records {@code queryGen} as answered once measurement and emission succeed. */
    public void ackQuery(int queryGen) {
        if (queryGen != 0) lastQueryGen = queryGen;
    }

    /** Deduplicates live ({@code queryGen == 0}) rect emissions while always allowing explicit answers. */
    public boolean shouldEmit(int[] payload) {
        if (payload[5] != 0) return true;
        if (hasEmitted
                && lastEmitted[0] == payload[0] && lastEmitted[1] == payload[1]
                && lastEmitted[2] == payload[2] && lastEmitted[3] == payload[3]
                && lastEmitted[4] == payload[4]) {
            return false;
        }
        hasEmitted = true;
        System.arraycopy(payload, 0, lastEmitted, 0, 6);
        return true;
    }

    /** Clears live dedup state when {@code SELECTION_RECT} listener turns off so re-subscribe re-emits. */
    public void onUnsubscribed() {
        hasEmitted = false;
    }

    /** Clips raw surface-space box against field viewport and encodes 6-word payload into {@code out}. */
    public static void finalizeAndEncode(
            float rx, float ry, float rw, float rh,
            float fx, float fy, float fw, float fh,
            boolean isRange, boolean rtl, boolean composing, int queryGen,
            int[] out) {
        final float fx1 = fx + Math.max(0f, fw);
        final float fy1 = fy + Math.max(0f, fh);
        final float rx1 = rx + Math.max(0f, rw);
        final float ry1 = ry + Math.max(0f, rh);
        final boolean clipped = rx < fx - 0.5f || rx1 > fx1 + 0.5f || ry < fy - 0.5f || ry1 > fy1 + 0.5f;
        final float cx0 = clamp(rx, fx, fx1);
        final float cy0 = clamp(ry, fy, fy1);
        final float cx1 = clamp(rx1, fx, fx1);
        final float cy1 = clamp(ry1, fy, fy1);
        final float w = isRange ? Math.max(0f, cx1 - cx0) : Math.max(2f, rw);
        final float h = Math.max(cy1 - cy0, isRange ? 0f : Math.max(1f, rh));
        int flags = NvTextInputSelectionPolicy.TEXT_INPUT_RECT_FLAG_PRESENT;
        if (isRange) flags |= NvTextInputSelectionPolicy.TEXT_INPUT_RECT_FLAG_RANGE;
        if (clipped) flags |= NvTextInputSelectionPolicy.TEXT_INPUT_RECT_FLAG_CLIPPED;
        if (rtl) flags |= NvTextInputSelectionPolicy.TEXT_INPUT_RECT_FLAG_RTL;
        if (composing) flags |= NvTextInputSelectionPolicy.TEXT_INPUT_RECT_FLAG_COMPOSING;
        out[0] = Float.floatToRawIntBits(Float.isFinite(cx0) ? cx0 : 0f);
        out[1] = Float.floatToRawIntBits(Float.isFinite(cy0) ? cy0 : 0f);
        out[2] = Float.floatToRawIntBits(Float.isFinite(w) && w > 0f ? w : 0f);
        out[3] = Float.floatToRawIntBits(Float.isFinite(h) && h > 0f ? h : 0f);
        out[4] = flags;
        out[5] = queryGen;
    }

    /** Measures an Android {@link EditText} caret or selection range into surface dp inside {@code out}. */
    public static boolean measureEditText(
            EditText edit, float density, int queryStart, int queryEnd,
            boolean composing, int queryGen, int[] out) {
        if (edit == null || edit.getWidth() <= 0 || edit.getHeight() <= 0) return false;
        final float invD = density > 0f && Float.isFinite(density) ? (1f / density) : 1f;
        float ox = 0f, oy = 0f;
        View cur = edit;
        while (cur != null && !(cur instanceof NvAndroidViewSurface)) {
            ox += cur.getX();
            oy += cur.getY();
            final ViewParent p = cur.getParent();
            if (p instanceof View) {
                final View pv = (View) p;
                ox -= pv.getScrollX();
                oy -= pv.getScrollY();
                cur = pv;
            } else {
                cur = null;
            }
        }
        final float fx = ox * invD;
        final float fy = oy * invD;
        final float fw = edit.getWidth() * invD;
        final float fh = edit.getHeight() * invD;
        final CharSequence cs = edit.getText() == null ? "" : edit.getText();
        final int textLen = cs.length();
        final int lo16;
        final int hi16;
        if (isLiveQuery(queryStart, queryGen)) {
            final int s0 = Math.max(0, Math.min(edit.getSelectionStart(), textLen));
            final int s1 = Math.max(0, Math.min(edit.getSelectionEnd(), textLen));
            lo16 = Math.min(s0, s1);
            hi16 = Math.max(s0, s1);
        } else {
            final int a = NvTextInputSelection.utf8ByteToUtf16Offset(cs, queryStart);
            final int b = NvTextInputSelection.utf8ByteToUtf16Offset(cs, queryEnd);
            lo16 = Math.min(a, b);
            hi16 = Math.max(a, b);
        }
        final boolean isRange = lo16 < hi16;
        final Layout layout = edit.getLayout();
        if (layout == null && textLen > 0) return false;
        if (layout != null) {
            final float padL = (edit.getTotalPaddingLeft() - edit.getScrollX()) * invD;
            final float padT = (edit.getTotalPaddingTop() - edit.getScrollY()) * invD;
            measureLayout(layout, textLen, fx, fy, fw, fh, padL, padT, invD, lo16, hi16, composing, queryGen, out);
            return true;
        }
        final boolean rtl = edit.getLayoutDirection() == View.LAYOUT_DIRECTION_RTL;
        final float rx0 = fx + edit.getTotalPaddingLeft() * invD;
        final float ry0 = fy + edit.getTotalPaddingTop() * invD;
        final float rx1 = rx0 + 2f;
        final float ry1 = ry0 + Math.max(1f, edit.getLineHeight() * invD);
        finalizeAndEncode(rx0, ry0, rx1 - rx0, ry1 - ry0, fx, fy, fw, fh, isRange, rtl, composing, queryGen, out);
        return true;
    }

    static void measureLayout(
            Layout layout, int textLen,
            float fx, float fy, float fw, float fh,
            float padL, float padT, float invD,
            int lo16, int hi16, boolean composing, int queryGen, int[] out) {
        final boolean isRange = lo16 < hi16;
        final int l0 = layout.getLineForOffset(lo16);
        final boolean rtl = (textLen > 0 && layout.isRtlCharAt(Math.min(hi16, textLen - 1)))
                || layout.getParagraphDirection(l0) == Layout.DIR_RIGHT_TO_LEFT;
        final float x0 = fx + padL + layout.getPrimaryHorizontal(lo16) * invD;
        final float t0 = fy + padT + layout.getLineTop(l0) * invD;
        final float b0 = fy + padT + layout.getLineBottom(l0) * invD;
        float rx0, ry0, rx1, ry1;
        if (isRange) {
            final int l1 = layout.getLineForOffset(hi16);
            float minX = Float.POSITIVE_INFINITY;
            float maxX = Float.NEGATIVE_INFINITY;
            float minY = Float.POSITIVE_INFINITY;
            float maxY = Float.NEGATIVE_INFINITY;
            int bidiBudget = 256;
            for (int ln = l0; ln <= l1; ln++) {
                final int ls = layout.getLineStart(ln);
                final int le = layout.getLineEnd(ln);
                final int a = Math.max(lo16, ls);
                final int b = Math.min(hi16, le);
                if (a >= b) continue; // strictly half-open `[ls, le)` intersection
                final float lt = fy + padT + layout.getLineTop(ln) * invD;
                final float lb = fy + padT + layout.getLineBottom(ln) * invD;
                minY = Math.min(minY, lt);
                maxY = Math.max(maxY, lb);
                final boolean atLineEnd = (b == le && ln < layout.getLineCount() - 1);
                if (a == ls && b == le) {
                    minX = Math.min(minX, layout.getLineLeft(ln));
                    maxX = Math.max(maxX, layout.getLineRight(ln));
                } else if (bidiBudget > 0 && (b - a) <= bidiBudget) {
                    bidiBudget -= (b - a);
                    final int endExcl = atLineEnd ? b : b + 1;
                    for (int i = a; i < endExcl; i++) {
                        final float px = layout.getPrimaryHorizontal(i);
                        minX = Math.min(minX, px);
                        maxX = Math.max(maxX, px);
                        if (i < b) {
                            final float sx = layout.getSecondaryHorizontal(i);
                            minX = Math.min(minX, sx);
                            maxX = Math.max(maxX, sx);
                        }
                    }
                    if (atLineEnd) {
                        final float edge = layout.getParagraphDirection(ln) == Layout.DIR_RIGHT_TO_LEFT
                                ? layout.getLineLeft(ln)
                                : layout.getLineRight(ln);
                        minX = Math.min(minX, edge);
                        maxX = Math.max(maxX, edge);
                    }
                } else {
                    minX = Math.min(minX, layout.getLineLeft(ln));
                    maxX = Math.max(maxX, layout.getLineRight(ln));
                }
            }
            if (Float.isFinite(minX)) {
                rx0 = fx + padL + minX * invD;
                rx1 = fx + padL + maxX * invD;
                ry0 = minY;
                ry1 = maxY;
            } else {
                final float x1 = fx + padL + layout.getPrimaryHorizontal(hi16) * invD;
                rx0 = Math.min(x0, x1);
                rx1 = Math.max(x0, x1);
                ry0 = t0;
                ry1 = Math.max(b0, fy + padT + layout.getLineBottom(l1) * invD);
            }
        } else {
            rx0 = x0;
            rx1 = x0 + 2f;
            ry0 = t0;
            ry1 = Math.max(t0 + 1f, b0);
        }
        finalizeAndEncode(rx0, ry0, rx1 - rx0, ry1 - ry0, fx, fy, fw, fh, isRange, rtl, composing, queryGen, out);
    }

    private static float clamp(float v, float lo, float hi) {
        return Math.max(lo, Math.min(hi, v));
    }
}
