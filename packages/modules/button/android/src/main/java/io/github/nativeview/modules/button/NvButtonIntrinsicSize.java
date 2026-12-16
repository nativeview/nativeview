package io.github.nativeview.modules.button;

import io.github.nativeview.host.LeafMeasure;
import io.github.nativeview.host.NativeRuntime;
import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.modules.button.generated.NvButtonPolicy;
import io.github.nativeview.modules.button.generated.NvButtonTables;

/** Intrinsic sizing shared by Android Views and Jetpack Compose button controls. */
public final class NvButtonIntrinsicSize {
    private final float[] textScratch = new float[2];

    /** Measures the content box of a standalone button using the host text measurer. */
    public boolean measure(NativeRuntime.TextMeasurer textMeasurer, LeafMeasure.Input in, float[] outWh) {
        if (LeafMeasure.hasVisualChildren(in.flags)) return false;
        final int sz = NvButtonStyle.clampSize(LeafMeasure.rowBits(in.rowWords, NvButtonTables.Button.SIZE, 1));
        final float minH = NvButtonPolicy.buttonHeightPx(sz);
        final float padX = NvButtonPolicy.buttonHpadPx(sz);
        final float padY = NvButtonPolicy.buttonVpadPx(sz);
        final float fontSize = (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_SIZE_EXPLICIT) != 0
                        && Float.isFinite(in.fontSize) && in.fontSize > 0f
                ? in.fontSize
                : NvButtonPolicy.buttonFontSizePx(sz);
        final int fontWeight = (in.flags & NvRuntimeAbi.LEAF_MEASURE_FONT_WEIGHT_EXPLICIT) != 0
                        && in.fontWeight > 0
                ? in.fontWeight
                : NvButtonStyle.DEFAULT_FONT_WEIGHT;
        final float expPx = LeafMeasure.clampNonNeg(in.paddingX);
        final float expPy = LeafMeasure.clampNonNeg(in.paddingY);
        final float expBw = LeafMeasure.clampNonNeg(in.borderWidth);
        final float extraPx = Math.max(0f, padX * 2f - expPx);
        final float extraPy = Math.max(0f, padY * 2f - expPy);
        final float minCw = Math.max(0f, minH - expPx - expBw * 2f);
        final float minCh = Math.max(0f, minH - expPy - expBw * 2f);
        float maxTextW = Float.POSITIVE_INFINITY;
        if (LeafMeasure.hasKnown(in.knownWidth)) {
            maxTextW = Math.max(0f, LeafMeasure.clampNonNeg(in.knownWidth) - extraPx);
        } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_DEFINITE) {
            maxTextW = Math.max(0f, LeafMeasure.clampNonNeg(in.availWidth) - extraPx);
        } else if (in.availWidthKind == NvRuntimeAbi.AVAIL_SPACE_MIN_CONTENT) {
            maxTextW = 0f;
        }
        final String label = LeafMeasure.rowStr(in.rowWords, in.textSlab, NvButtonTables.Button.LABEL);
        float textW = 0f;
        float textH = fontSize * 1.2f;
        if (!label.isEmpty() && textMeasurer != null) {
            textScratch[0] = 0f;
            textScratch[1] = 0f;
            textMeasurer.measure(label, fontSize, fontWeight, maxTextW, textScratch);
            textW = LeafMeasure.clampNonNeg(textScratch[0]);
            textH = Math.max(textH, LeafMeasure.clampNonNeg(textScratch[1]));
        }
        if (LeafMeasure.rowBits(in.rowWords, NvButtonTables.Button.LOADING, 0) != 0) {
            final float spinner = Math.max(12f, fontSize);
            textW = textW > 0f ? textW + spinner + 6f : spinner;
            textH = Math.max(textH, spinner);
        }
        final float intrinsicW = Math.max(minCw, textW + extraPx);
        final float intrinsicH = Math.max(minCh, textH + extraPy);
        outWh[0] = LeafMeasure.hasKnown(in.knownWidth) ? LeafMeasure.clampNonNeg(in.knownWidth) : intrinsicW;
        outWh[1] = LeafMeasure.hasKnown(in.knownHeight) ? LeafMeasure.clampNonNeg(in.knownHeight) : intrinsicH;
        return true;
    }
}
