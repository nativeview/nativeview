package io.github.nativeview.host;

import java.util.ArrayList;
import java.util.List;

/**
 * Test builder of {@link ParagraphRuns}: runs are appended in order over {@code text} and every
 * setter after {@link #run} styles the last run.
 */
public final class ParagraphRunsBuilder {
    private static final class Run {
        int start, end, nodeId, flags, weight = 400, style, lineHeightUnit;
        float size, letterSpacing, lineHeight, baselineShift;
        String family = "", variations, features;
    }

    private final String text;
    private final List<Run> runs = new ArrayList<>();
    private int textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap;

    public ParagraphRunsBuilder(String text) {
        this.text = text;
    }

    /** Appends a run over UTF-16 {@code [start, end)} at {@code size} logical points. */
    public ParagraphRunsBuilder run(int start, int end, float size) {
        final Run r = new Run();
        r.start = start;
        r.end = end;
        r.size = size;
        runs.add(r);
        return this;
    }

    private Run last() {
        return runs.get(runs.size() - 1);
    }

    public ParagraphRunsBuilder node(int id) { last().nodeId = id; return this; }
    public ParagraphRunsBuilder flags(int flags) { last().flags = flags; return this; }
    public ParagraphRunsBuilder weight(int weight) { last().weight = weight; return this; }
    public ParagraphRunsBuilder fontStyle(int style) { last().style = style; return this; }
    public ParagraphRunsBuilder family(String family) { last().family = family; return this; }
    public ParagraphRunsBuilder variations(String css) { last().variations = css; return this; }
    public ParagraphRunsBuilder features(String css) { last().features = css; return this; }
    public ParagraphRunsBuilder letterSpacing(float ls) { last().letterSpacing = ls; return this; }
    public ParagraphRunsBuilder baselineShift(float shift) { last().baselineShift = shift; return this; }

    public ParagraphRunsBuilder lineHeight(float value, int unit) {
        last().lineHeight = value;
        last().lineHeightUnit = unit;
        return this;
    }

    public ParagraphRunsBuilder align(int align) { textAlign = align; return this; }
    public ParagraphRunsBuilder baseDirection(int dir) { baseDirection = dir; return this; }
    public ParagraphRunsBuilder maxLines(int lines) { maxLines = lines; return this; }
    public ParagraphRunsBuilder whiteSpace(int ws) { whiteSpace = ws; return this; }

    public ParagraphRuns build() {
        final int n = runs.size();
        final int[] starts = new int[n], ends = new int[n], nodes = new int[n], flags = new int[n];
        final int[] weights = new int[n], styles = new int[n], units = new int[n];
        final float[] sizes = new float[n], ls = new float[n], lh = new float[n], shifts = new float[n];
        final String[] families = new String[n], variations = new String[n], features = new String[n];
        for (int i = 0; i < n; i++) {
            final Run r = runs.get(i);
            starts[i] = r.start; ends[i] = r.end; nodes[i] = r.nodeId; flags[i] = r.flags;
            weights[i] = r.weight; styles[i] = r.style; units[i] = r.lineHeightUnit;
            sizes[i] = r.size; ls[i] = r.letterSpacing; lh[i] = r.lineHeight; shifts[i] = r.baselineShift;
            families[i] = r.family; variations[i] = r.variations; features[i] = r.features;
        }
        return new ParagraphRuns(text, starts, ends, nodes, flags, sizes, weights, styles, families, variations,
                features, ls, lh, units, shifts, textAlign, baseDirection, maxLines, whiteSpace, wordBreak, overflowWrap);
    }
}
