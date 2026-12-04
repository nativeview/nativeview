package dev.nve.host;

import dev.nve.host.generated.NveRuntimeAbi;
import dev.nve.host.generated.NveTables;

/**
 * How a native host realizes one runtime node from its published tables, shared by every Java /
 * Kotlin renderer (Android Views, Compose): the node kind from table presence, pressability from
 * {@code nve.interaction}, and the inherited {@code nve.typography} text style.
 */
public final class SceneSemantics {
    private SceneSemantics() {}

    /** Node index of {@code NodeId::ROOT}. */
    public static final int ROOT_INDEX = 1;

    /** How a node is realized by core tables (component modules dispatch via backend registries). */
    public enum Kind { CONTAINER, TEXT, INPUT, SCROLL }

    /** The frame's standard core tables ({@code null} when not published), re-bound per frame. */
    public static final class Tables {
        public TableReader layout;
        public TableReader visual;
        public TableReader typography;
        public TableReader text;
        public TableReader input;
        public TableReader scroll;
        public TableReader interaction;
        public TableReader accessibility;
        public TableReader debugId;
        public TableReader overlay;

        public Tables bind(SceneReader s) {
            layout = s.findTable(NveTables.Layout.KEY);
            visual = s.findTable(NveTables.Visual.KEY);
            typography = s.findTable(NveTables.Typography.KEY);
            text = s.findTable(NveTables.Text.KEY);
            input = s.findTable(NveTables.TextInput.KEY);
            scroll = s.findTable(NveTables.Scroll.KEY);
            interaction = s.findTable(NveTables.Interaction.KEY);
            accessibility = s.findTable(NveTables.Accessibility.KEY);
            debugId = s.findTable(NveTables.DebugId.KEY);
            overlay = s.findTable(NveTables.Overlay.KEY);
            return this;
        }
    }

    /**
     * True when node {@code index} is effectively {@code display: none}: the runtime's
     * {@code box_kinds} fact (the full cascade incl. {@code show_on}, {@code @media},
     * {@code @container}, state rules, a closed {@code nve.overlay}), never the raw
     * {@code nve.layout.display} base row.
     */
    public static boolean displayNone(SceneReader s, int index) {
        return index >= 0 && s.facts().boxKindsAt(index) == NveRuntimeAbi.BOX_KIND_NONE;
    }

    /** True when {@code index} carries an {@code nve.overlay} table row. */
    public static boolean hasOverlay(SceneReader s, Tables t, int index) {
        return t.overlay != null && s.rowOf(t.overlay, index) >= 0;
    }

    /**
     * An overlay root that is not in the top layer this frame (closed, or open but not hoisted):
     * hosts keep its subtree realized but hidden (excluded from paint, hit-testing, focus and
     * accessibility), so reopening shows the same native views with their text, scroll and IME
     * state. O(1) through {@code top_layer_states}; descendants inherit the hiding natively.
     */
    public static boolean isHiddenOverlayRoot(SceneReader s, Tables t, int index) {
        return hasOverlay(s, t, index) && !isHoisted(s, index);
    }

    /**
     * True when {@code index} is a hoisted top-layer root this frame: the one node that leaves its
     * scene parent's children (rendered in the top layer instead). A closed overlay, or an open one
     * a {@code display: none} ancestor keeps out of the top layer, stays nested and hidden.
     */
    public static boolean isHoisted(SceneReader s, int index) {
        return s.overlays().topLayerState(s.nodeId(index)) == NveRuntimeAbi.TOP_LAYER_STATE_HOISTED;
    }

    public static Kind kindOf(SceneReader s, Tables t, int index) {
        if (s.rowOf(t.input, index) >= 0) return Kind.INPUT;
        if (s.rowOf(t.scroll, index) >= 0) return Kind.SCROLL;
        if (s.paragraphSlot(index) >= 0) return Kind.TEXT;
        if (s.rowOf(t.text, index) >= 0 && s.childCount(index) == 0) return Kind.TEXT;
        return Kind.CONTAINER;
    }

    /** {@code nve.interaction.disabled}. */
    public static boolean disabled(SceneReader s, Tables t, int index) {
        final int r = s.rowOf(t.interaction, index);
        return r >= 0 && t.interaction.bool(r, NveTables.Interaction.DISABLED);
    }

    /** Subscribed to presses ({@code InteractionEventSet.PRESS}) and not disabled. */
    public static boolean pressable(SceneReader s, Tables t, int index) {
        final int r = s.rowOf(t.interaction, index);
        return r >= 0 && !t.interaction.bool(r, NveTables.Interaction.DISABLED)
                && (t.interaction.events(r, NveTables.Interaction.EVENTS_WORD)
                        & NveTables.Values.InteractionEventSet.PRESS) != 0;
    }

    /** {@code v} when finite, else {@code fallback} (hostile / corrupt rows never reach the UI as NaN). */
    public static float finite(float v, float fallback) {
        return Float.isFinite(v) ? v : fallback;
    }

    private static final int[] TYPO_DEFAULTS = NveTables.Typography.defaults();
    public static final int DEFAULT_COLOR = NveTables.Typography.COLOR.extract(TYPO_DEFAULTS[NveTables.Typography.COLOR.word]);
    public static final float DEFAULT_FONT_SIZE =
            Float.intBitsToFloat(NveTables.Typography.FONT_SIZE.extract(TYPO_DEFAULTS[NveTables.Typography.FONT_SIZE.word]));
    public static final int DEFAULT_FONT_WEIGHT =
            NveTables.Typography.FONT_WEIGHT.extract(TYPO_DEFAULTS[NveTables.Typography.FONT_WEIGHT.word]);
    private static final int COLOR_BIT = NveTables.Typography.COLOR.explicitMask();
    private static final int FONT_SIZE_BIT = NveTables.Typography.FONT_SIZE.explicitMask();
    private static final int LETTER_SPACING_BIT = NveTables.Typography.LETTER_SPACING.explicitMask();
    private static final int FONT_WEIGHT_BIT = NveTables.Typography.FONT_WEIGHT.explicitMask();
    private static final int FONT_STYLE_BIT = NveTables.Typography.FONT_STYLE.explicitMask();
    private static final int TEXT_ALIGN_BIT = NveTables.Typography.TEXT_ALIGN.explicitMask();
    private static final int USER_SELECT_BIT = NveTables.Typography.USER_SELECT.explicitMask();
    private static final int STYLE_FIELDS = COLOR_BIT | FONT_SIZE_BIT | LETTER_SPACING_BIT
            | FONT_WEIGHT_BIT | FONT_STYLE_BIT | TEXT_ALIGN_BIT | USER_SELECT_BIT;

    /** Resolves inherited {@code nve.typography.color} using pre-resolved {@code typo} (or {@link #DEFAULT_COLOR}). */
    public static int resolveInheritedColor(SceneReader scene, TableReader typo, int nodeIndex) {
        if (scene == null || typo == null || nodeIndex <= 0) return DEFAULT_COLOR;
        for (int i = nodeIndex, steps = 0; i > 0 && steps < scene.nodeCapacity(); steps++) {
            final int row = scene.rowOf(typo, i);
            if (row >= 0 && (typo.explicitMask(row) & COLOR_BIT) != 0) {
                return typo.color(row, NveTables.Typography.COLOR);
            }
            final int parent = scene.parent(i);
            i = parent == 0 ? 0 : scene.resolve(parent);
        }
        return DEFAULT_COLOR;
    }

    /** Inherited text style: explicit fields (hidden word 0 mask) win, ancestors fill the rest. */
    public static final class TextStyle {
        public int color;
        public float fontSize;
        public boolean hasFontSize;
        public float letterSpacing;
        public int fontWeight;
        public boolean italic;
        public int align;
        public int userSelect;

        /**
         * Resolves node {@code index}'s style by walking at most {@code nodeCapacity} ancestors (a
         * corrupt parent cycle cannot hang); returns {@code this}.
         */
        public TextStyle resolve(SceneReader s, Tables t, int index) {
            return resolve(s, t != null ? t.typography : null, index);
        }

        /** Resolves node {@code index}'s style using a pre-resolved {@code nve.typography} table. */
        public TextStyle resolve(SceneReader s, TableReader ty, int index) {
            color = DEFAULT_COLOR;
            fontSize = DEFAULT_FONT_SIZE;
            hasFontSize = false;
            letterSpacing = 0f;
            fontWeight = DEFAULT_FONT_WEIGHT;
            italic = false;
            align = NveTables.Values.TextAlign.START;
            userSelect = NveTables.Values.UserSelect.AUTO;
            if (s == null || index <= 0) return this;
            int pending = STYLE_FIELDS;
            for (int i = index, steps = 0; ty != null && i > 0 && pending != 0 && steps < s.nodeCapacity(); steps++) {
                final int r = s.rowOf(ty, i);
                if (r >= 0) {
                    final int set = ty.explicitMask(r) & pending;
                    if ((set & COLOR_BIT) != 0) color = ty.color(r, NveTables.Typography.COLOR);
                    if ((set & FONT_SIZE_BIT) != 0) {
                        final float size = ty.f32(r, NveTables.Typography.FONT_SIZE);
                        if (size > 0f && Float.isFinite(size)) {
                            fontSize = size;
                            hasFontSize = true;
                        } else {
                            fontSize = DEFAULT_FONT_SIZE;
                        }
                    }
                    if ((set & LETTER_SPACING_BIT) != 0) {
                        final float ls = ty.f32(r, NveTables.Typography.LETTER_SPACING);
                        letterSpacing = Float.isFinite(ls) ? ls : 0f;
                    }
                    if ((set & FONT_WEIGHT_BIT) != 0) fontWeight = ty.u32(r, NveTables.Typography.FONT_WEIGHT);
                    if ((set & FONT_STYLE_BIT) != 0) {
                        italic = ty.u32(r, NveTables.Typography.FONT_STYLE) != NveTables.Values.FontStyle.NORMAL;
                    }
                    if ((set & TEXT_ALIGN_BIT) != 0) align = ty.u32(r, NveTables.Typography.TEXT_ALIGN);
                    if ((set & USER_SELECT_BIT) != 0) userSelect = ty.u32(r, NveTables.Typography.USER_SELECT);
                    pending &= ~set;
                }
                final int parent = s.parent(i);
                i = parent == 0 ? 0 : s.resolve(parent);
            }
            return this;
        }
    }
}
