package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

/**
 * How a native host realizes one runtime node from its published tables, shared by every Java /
 * Kotlin renderer (Android Views, Compose): the node kind from table presence, pressability from
 * {@code nv.interaction}, and the inherited {@code nv.typography} text style.
 */
public final class SceneSemantics {
    private SceneSemantics() {}

    /** Node index of {@code NodeId::ROOT}. */
    public static final int ROOT_INDEX = 1;

    /** How a node is realized by core tables (component modules dispatch via backend registries). */
    public enum Kind { CONTAINER, TEXT, SCROLL }

    /** The frame's standard core tables ({@code null} when not published), re-bound per frame. */
    public static final class Tables {
        public TableReader layout, visual, typography, text, scroll, interaction, accessibility, debugId, overlay, transform, sharedTransition;
        public long stackingContextMaskLo, stackingContextMaskHi;
        int[] compositorAnimNodeIds;
        byte[] compositorAnimProps;
        int compositorAnimCount;

        public Tables bind(SceneReader s) {
            layout = s.findTable(NvTables.Layout.KEY); visual = s.findTable(NvTables.Visual.KEY);
            typography = s.findTable(NvTables.Typography.KEY); text = s.findTable(NvTables.Text.KEY);
            scroll = s.findTable(NvTables.Scroll.KEY); interaction = s.findTable(NvTables.Interaction.KEY);
            accessibility = s.findTable(NvTables.Accessibility.KEY); debugId = s.findTable(NvTables.DebugId.KEY);
            overlay = s.findTable(NvTables.Overlay.KEY); transform = s.findTable(NvTables.Transform.KEY);
            sharedTransition = s.findTable(NvTables.SharedTransition.KEY);
            SceneStacking.bindStackingContextTables(s, this);
            compositorAnimCount = 0;
            return this;
        }
        public void markStackingContextSlot(int slot) {
            if (slot >= 0 && slot < 64) stackingContextMaskLo |= (1L << slot);
            else if (slot >= 64 && slot < 128) stackingContextMaskHi |= (1L << (slot - 64));
        }
        public void addCompositorAnimation(int nodeId, int property) {
            if (compositorAnimNodeIds == null || compositorAnimCount == compositorAnimNodeIds.length) {
                final int next = compositorAnimNodeIds == null ? 8 : compositorAnimNodeIds.length * 2;
                compositorAnimNodeIds = compositorAnimNodeIds == null ? new int[next] : java.util.Arrays.copyOf(compositorAnimNodeIds, next);
                compositorAnimProps = compositorAnimProps == null ? new byte[next] : java.util.Arrays.copyOf(compositorAnimProps, next);
            }
            compositorAnimNodeIds[compositorAnimCount] = nodeId;
            compositorAnimProps[compositorAnimCount++] = (byte) property;
        }
    }

    /** True when {@code index} is effectively {@code display: none} (from {@code box_kinds}). */
    public static boolean displayNone(SceneReader s, int index) { return index >= 0 && s.facts().boxKindsAt(index) == NvRuntimeAbi.BOX_KIND_NONE; }

    /** True when {@code index} is effectively {@code display: contents} (box-less wrapper). */
    public static boolean displayContents(SceneReader s, int index) { return index > ROOT_INDEX && s.facts().boxKindsAt(index) == NvRuntimeAbi.BOX_KIND_CONTENTS; }

    /** Nearest box-generating ancestor index of {@code index}, skipping {@code display: contents} and inline wrappers. */
    public static int boxParentIndex(SceneReader s, int index) {
        final int cap = s.nodeCapacity();
        int p = s.parent(index), cur = p == 0 ? 0 : s.resolve(p);
        for (int steps = 0; cur > ROOT_INDEX && (displayContents(s, cur) || s.isInline(cur)) && steps < cap; steps++) {
            p = s.parent(cur); cur = p == 0 ? 0 : s.resolve(p);
        }
        return cur;
    }

    /** True when {@code index} has any live non-inline, non-hoisted box descendant. */
    public static boolean hasBoxChildren(SceneReader s, int index) { return hasBoxChildrenDepth(s, index, 0); }

    private static boolean hasBoxChildrenDepth(SceneReader s, int index, int depth) {
        if (s == null || index <= 0 || depth >= s.nodeCapacity()) return false;
        for (int k = 0, n = s.childCount(index); k < n; k++) {
            final int c = s.resolve(s.childId(index, k));
            if (c <= 0 || !s.isLive(c) || isHoisted(s, c)) continue;
            if ((s.isInline(c) || displayContents(s, c)) ? hasBoxChildrenDepth(s, c, depth + 1) : true) return true;
        }
        return false;
    }

    /** True when {@code index} carries an {@code nv.overlay} table row. */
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
        return s.overlays().topLayerState(s.nodeId(index)) == NvRuntimeAbi.TOP_LAYER_STATE_HOISTED;
    }

    /**
     * True when {@code index} has a live child that takes a box of its own (not inline, hoisted, or
     * {@code display: none} per {@code box_kinds}): control leaves then host the children in a
     * container instead of their standalone native widget.
     */
    public static boolean hasVisualChildren(SceneReader s, int index, TableReader layout) {
        if (s == null || index <= 0) return false;
        final int count = s.childCount(index);
        for (int k = 0; k < count; k++) {
            final int child = s.resolve(s.childId(index, k));
            if (child <= 0 || !s.isLive(child)) continue;
            if (s.isInline(child) || isHoisted(s, child) || displayNone(s, child)) continue;
            return true;
        }
        return false;
    }

    public static Kind kindOf(SceneReader s, Tables t, int index) {
        if (s.rowOf(t.scroll, index) >= 0) return Kind.SCROLL;
        if (s.paragraphSlot(index) >= 0) return Kind.TEXT;
        if (s.rowOf(t.text, index) >= 0 && s.childCount(index) == 0) return Kind.TEXT;
        return Kind.CONTAINER;
    }

    /** Own {@code nv.text} on a non-paragraph container/scroll node (mixed text + child elements), or {@code ""}. */
    public static String ownTextOf(SceneReader s, Tables t, int index) {
        if (s == null || t == null || t.text == null || index <= 0 || s.paragraphSlot(index) >= 0) return "";
        final int r = s.rowOf(t.text, index);
        if (r < 0) return "";
        return applyInheritedTextTransform(s, t, index, s.text(t.text, r, NvTables.Text.TEXT));
    }

    /** Applies inherited {@code Typography.text_transform} to fallback text outside compiled paragraphs. */
    public static String applyInheritedTextTransform(SceneReader s, Tables t, int index, String text) {
        if (text == null || text.isEmpty() || s == null || t == null || t.typography == null || index <= 0) {
            return text == null ? "" : text;
        }
        int tt = NvTables.Values.TextTransform.NONE;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int row = s.rowOf(t.typography, i);
            if (row >= 0 && (t.typography.explicitMask(row) & TEXT_TRANSFORM_BIT) != 0) {
                tt = t.typography.u32(row, NvTables.Typography.TEXT_TRANSFORM);
                break;
            }
            final int parent = s.parent(i);
            i = parent == 0 ? 0 : s.resolve(parent);
        }
        return applyTextTransform(text, tt);
    }

    /** Applies {@link NvTables.Values.TextTransform} to fallback text outside compiled paragraphs. */
    public static String applyTextTransform(String text, int transform) {
        if (text == null || text.isEmpty() || transform == NvTables.Values.TextTransform.NONE) return text == null ? "" : text;
        if (transform == NvTables.Values.TextTransform.UPPERCASE) return text.toUpperCase(java.util.Locale.ROOT);
        if (transform == NvTables.Values.TextTransform.LOWERCASE) return text.toLowerCase(java.util.Locale.ROOT);
        if (transform == NvTables.Values.TextTransform.CAPITALIZE) {
            final StringBuilder out = new StringBuilder(text.length());
            boolean atWordStart = true;
            for (int off = 0; off < text.length(); ) {
                final int cp = text.codePointAt(off);
                off += Character.charCount(cp);
                if (Character.isLetterOrDigit(cp)) {
                    if (atWordStart) {
                        out.append(new String(Character.toChars(cp)).toUpperCase(java.util.Locale.ROOT));
                        atWordStart = false;
                    } else {
                        out.appendCodePoint(cp);
                    }
                } else {
                    out.appendCodePoint(cp);
                    if (cp != '\'' && cp != '\u2019') atWordStart = true;
                }
            }
            return out.toString();
        }
        return text;
    }

    private static boolean ownInteractionBool(SceneReader s, Tables t, int index, FieldSpec field) {
        if (s == null || t == null || t.interaction == null || index <= 0) return false;
        final int r = s.rowOf(t.interaction, index);
        return r >= 0 && t.interaction.bool(r, field);
    }

    /** True when node {@code index} itself sets {@code nv.interaction.disabled}. */
    public static boolean ownDisabled(SceneReader s, Tables t, int index) { return ownInteractionBool(s, t, index, NvTables.Interaction.DISABLED); }

    /** True when {@code index} sets {@code nv.interaction.keep_focus_on_press} (a press never moves focus). */
    public static boolean keepFocusOnPress(SceneReader s, Tables t, int index) { return ownInteractionBool(s, t, index, NvTables.Interaction.KEEP_FOCUS_ON_PRESS); }

    /** True when {@code index} or any ancestor sets boolean {@code field} on {@code nv.interaction}. */
    static boolean inheritedInteractionBool(SceneReader s, Tables t, int index, FieldSpec field) {
        if (s == null || t == null || t.interaction == null || index <= 0) return false;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int r = s.rowOf(t.interaction, i);
            if (r >= 0 && t.interaction.bool(r, field)) return true;
            final int parent = s.parent(i);
            i = parent == 0 ? 0 : s.resolve(parent);
        }
        return false;
    }

    /** True when {@code index} or any ancestor sets {@code nv.interaction.disabled}. */
    public static boolean disabled(SceneReader s, Tables t, int index) { return inheritedInteractionBool(s, t, index, NvTables.Interaction.DISABLED); }

    /** True when node {@code index} subscribes to presses ({@code InteractionEventSet.PRESS}). */
    public static boolean hasPressEvent(SceneReader s, Tables t, int index) {
        if (s == null || t == null || t.interaction == null || index <= 0) return false;
        final int r = s.rowOf(t.interaction, index);
        return r >= 0
                && (t.interaction.events(r, NvTables.Interaction.EVENTS_WORD)
                        & NvTables.Values.InteractionEventSet.PRESS) != 0;
    }

    /** Subscribed to presses ({@code InteractionEventSet.PRESS}) and not in a disabled subtree. */
    public static boolean pressable(SceneReader s, Tables t, int index) { return hasPressEvent(s, t, index) && !disabled(s, t, index); }

    /** Whether {@code raw} is a {@code BlendMode}. */
    public static boolean isValidBlendMode(int raw) {
        return raw >= 0 && raw <= NvRuntimeAbi.OVERRIDE_MIX_BLEND_MODE_MAX;
    }

    /** True when CSS-inherited {@code Visual.VISIBILITY} resolves to {@code Visibility.HIDDEN}. */
    public static boolean effectiveVisibilityHidden(SceneReader s, Tables t, int index) {
        if (s == null || t == null || t.visual == null || index <= 0) return false;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int r = s.rowOf(t.visual, i);
            if (r >= 0) {
                final int vis = t.visual.u32(r, NvTables.Visual.VISIBILITY);
                if (vis == NvTables.Values.Visibility.HIDDEN) return true;
                if (vis == NvTables.Values.Visibility.VISIBLE) return false;
            }
            final int p = s.parent(i);
            i = p == 0 ? 0 : s.resolve(p);
        }
        return false;
    }

    /**
     * Resolves inherited {@code Visual.COLOR_SCHEME} by walking from {@code index} up to the root
     * for the nearest explicit {@code ColorSchemeHint.LIGHT} or {@code ColorSchemeHint.DARK}, or
     * {@code ColorSchemeHint.AUTO} when unset.
     */
    public static int effectiveColorScheme(SceneReader s, Tables t, int index) {
        return effectiveColorScheme(s, t != null ? t.visual : null, index);
    }

    /** Resolves inherited {@code Visual.COLOR_SCHEME} using a pre-resolved {@code nv.visual} table. */
    public static int effectiveColorScheme(SceneReader s, TableReader visual, int index) {
        if (s == null || visual == null || index <= 0) return NvTables.Values.ColorSchemeHint.AUTO;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int r = s.rowOf(visual, i);
            if (r >= 0) {
                final int cs = visual.u32(r, NvTables.Visual.COLOR_SCHEME);
                if (cs == NvTables.Values.ColorSchemeHint.LIGHT || cs == NvTables.Values.ColorSchemeHint.DARK) return cs;
            }
            final int p = s.parent(i);
            i = p == 0 ? 0 : s.resolve(p);
        }
        return NvTables.Values.ColorSchemeHint.AUTO;
    }

    /**
     * Whether {@code index} paints in the dark color scheme: its {@link #effectiveColorScheme}, or
     * {@code systemDark} (the host's own appearance) when no ancestor sets one.
     */
    public static boolean isDark(SceneReader s, Tables t, int index, boolean systemDark) {
        final int cs = effectiveColorScheme(s, t, index);
        if (cs == NvTables.Values.ColorSchemeHint.DARK) return true;
        if (cs == NvTables.Values.ColorSchemeHint.LIGHT) return false;
        return systemDark;
    }

    /** True when {@code role="presentation"} applies without WAI-ARIA focusable/global-ARIA conflict. */
    public static boolean isEffectivePresentation(SceneReader s, Tables t, int index, int a11yRow) {
        if (s == null || t == null || t.accessibility == null || a11yRow < 0) return false;
        final TableReader a = t.accessibility;
        if (a.u32Or(a11yRow, NvTables.Accessibility.ROLE, -1) != NvTables.Values.AriaRole.PRESENTATION) return false;
        if (!disabled(s, t, index) && s.facts().focusableAt(index) != 0) return false;
        return s.text(a, a11yRow, NvTables.Accessibility.LABEL).isEmpty()
                && s.text(a, a11yRow, NvTables.Accessibility.HINT).isEmpty() && s.text(a, a11yRow, NvTables.Accessibility.KEY_SHORTCUTS).isEmpty()
                && a.u32(a11yRow, NvTables.Accessibility.RELATIONS) == 0 && !a.isPresent(a11yRow, NvTables.Accessibility.LIVE)
                && !a.isPresent(a11yRow, NvTables.Accessibility.CURRENT)
                && !a.bool(a11yRow, NvTables.Accessibility.INVALID)
                && !a.bool(a11yRow, NvTables.Accessibility.BUSY)
                && !a.isPresent(a11yRow, NvTables.Accessibility.HAS_POPUP);
    }

    /** True when CSS-inherited {@code Interaction.POINTER_EVENTS} resolves to {@code PointerEvents.NONE}. */
    public static boolean pointerEventsNone(SceneReader s, Tables t, int index) {
        if (s == null || t == null || t.interaction == null || index <= 0) return false;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int r = s.rowOf(t.interaction, i);
            final int pe = r >= 0 ? t.interaction.u32Or(r, NvTables.Interaction.POINTER_EVENTS, -1) : -1;
            if (pe >= 0) return pe == NvTables.Values.PointerEvents.NONE;
            final int p = s.parent(i);
            i = p == 0 ? 0 : s.resolve(p);
        }
        return false;
    }

    /** True when any live ancestor of {@code index} carries {@code Accessibility.HIDDEN},
     * {@code Accessibility.UNTIL_FOUND}, or {@code Interaction.INERT}. */
    public static boolean hasHiddenA11yAncestor(SceneReader s, Tables t, int index) {
        if (s == null || t == null || index <= ROOT_INDEX) return false;
        int p = s.parent(index);
        for (int steps = 0; p != 0 && steps < s.nodeCapacity(); steps++) {
            final int i = s.resolve(p);
            if (i <= 0) break;
            if (t.accessibility != null) {
                final int r = s.rowOf(t.accessibility, i);
                if (r >= 0 && (t.accessibility.bool(r, NvTables.Accessibility.HIDDEN)
                        || t.accessibility.bool(r, NvTables.Accessibility.UNTIL_FOUND))) return true;
            }
            if (t.interaction != null) {
                final int ir = s.rowOf(t.interaction, i);
                if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.INERT)) return true;
            }
            if (i == ROOT_INDEX) break;
            p = s.parent(i);
        }
        return false;
    }

    /** Human-readable screen-reader phrase for {@code NvTables.Values.AriaCurrent} ({@code < 0} = none). */
    public static String ariaCurrentLabel(int current) {
        if (current < 0) return "";
        switch (current) {
            case NvTables.Values.AriaCurrent.PAGE: return "current page";
            case NvTables.Values.AriaCurrent.STEP: return "current step";
            case NvTables.Values.AriaCurrent.LOCATION: return "current location";
            case NvTables.Values.AriaCurrent.DATE: return "current date";
            case NvTables.Values.AriaCurrent.TIME: return "current time";
            default: return "current";
        }
    }

    /** Human-readable screen-reader phrase for {@code NvTables.Values.AriaTriState} expanded ({@code < 0} = none). */
    public static String ariaExpandedLabel(int expanded) {
        if (expanded < 0) return "";
        return expanded == NvTables.Values.AriaTriState.FALSE ? "collapsed" : "expanded";
    }

    /** Combines {@code value_text} and {@code current} into one Android/Compose {@code stateDescription}. */
    public static String stateDescription(String valueText, int current) {
        return stateDescription(valueText, current, -1, false);
    }

    /** Combines {@code value_text}, {@code current}, and {@code expanded} into one {@code stateDescription}. */
    public static String stateDescription(String valueText, int current, int expanded) {
        return stateDescription(valueText, current, expanded, false);
    }

    /** Combines {@code value_text}, {@code current}, {@code expanded}, and {@code required} into one {@code stateDescription}. */
    public static String stateDescription(String valueText, int current, int expanded, boolean required) {
        final String cur = ariaCurrentLabel(current);
        final String exp = ariaExpandedLabel(expanded);
        final StringBuilder sb = new StringBuilder();
        if (valueText != null && !valueText.isEmpty()) sb.append(valueText);
        if (!cur.isEmpty()) { if (sb.length() > 0) sb.append(", "); sb.append(cur); }
        if (!exp.isEmpty()) { if (sb.length() > 0) sb.append(", "); sb.append(exp); }
        if (required) { if (sb.length() > 0) sb.append(", "); sb.append("required"); }
        return sb.toString();
    }

    /**
     * Content-box insets of node {@code index} in logical points, written to {@code out} as
     * {@code [left, top, right, bottom]}: {@code nv.visual.border_width} (all sides) plus
     * {@code nv.layout} padding, percent padding resolving against the box parent's width as in
     * CSS. Mirrors the C++ {@code NodeGeometry::content}; native leaves that lay their own text
     * out (text fields) inset it by these so app padding (e.g. room for a leading icon) holds.
     */
    public static void contentInsets(SceneReader s, Tables t, int index, float[] out) {
        final int vRow = t.visual == null ? -1 : s.rowOf(t.visual, index);
        final float border = vRow < 0 ? 0f : Math.max(0f, finite(t.visual.f32(vRow, NvTables.Visual.BORDER_WIDTH), 0f));
        final int lRow = t.layout == null ? -1 : s.rowOf(t.layout, index);
        final int parent = boxParentIndex(s, index);
        final float basis = s.width(parent >= ROOT_INDEX ? parent : index);
        out[0] = border + padding(t.layout, lRow, NvTables.Layout.PADDING_LEFT, basis);
        out[1] = border + padding(t.layout, lRow, NvTables.Layout.PADDING_TOP, basis);
        out[2] = border + padding(t.layout, lRow, NvTables.Layout.PADDING_RIGHT, basis);
        out[3] = border + padding(t.layout, lRow, NvTables.Layout.PADDING_BOTTOM, basis);
    }

    private static float padding(TableReader layout, int row, FieldSpec field, float basis) {
        if (row < 0) return 0f;
        final int word = layout.u32(row, field);
        final float v = Length.value(word);
        final float px = Length.unit(word) == Length.POINTS ? v : Length.unit(word) == Length.PERCENT ? basis * v / 100f : 0f;
        return Float.isFinite(px) ? Math.max(0f, px) : 0f;
    }

    /** {@code v} when finite, else {@code fallback} (hostile / corrupt rows never reach the UI as NaN). */
    public static float finite(float v, float fallback) { return Float.isFinite(v) ? v : fallback; }

    /**
     * True when {@code nv.visual} row {@code vr} sets {@code border-radius: 0} and nothing else that
     * paints a box (fill, border, opacity, z-index, shadows, outline, visibility, overflow, color
     * scheme): an author squaring a control's corners rather than a row published for other styles.
     */
    public static boolean isExplicitZeroRadius(
            TableReader visual, int vr, boolean hasBg, boolean hasBorder, boolean hasOpacity) {
        if (visual == null || vr < 0) return false;
        if (finite(visual.f32(vr, NvTables.Visual.BORDER_RADIUS), 0f) != 0f) return false;
        return !hasBg
                && visual.u32(vr, NvTables.Visual.BACKGROUND_FILL) == 0
                && !hasBorder
                && !hasOpacity
                && !visual.isPresent(vr, NvTables.Visual.Z_INDEX)
                && visual.u32(vr, NvTables.Visual.BOX_SHADOWS) == 0
                && finite(visual.f32(vr, NvTables.Visual.OUTLINE_WIDTH), 0f) <= 0f
                && visual.u32(vr, NvTables.Visual.VISIBILITY) == NvTables.Values.Visibility.INHERIT
                && visual.u32(vr, NvTables.Visual.OVERFLOW_X) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.OVERFLOW_Y) == NvTables.Values.Overflow.VISIBLE
                && visual.u32(vr, NvTables.Visual.COLOR_SCHEME) == NvTables.Values.ColorSchemeHint.AUTO;
    }

    /** The node's own explicit positive {@code nv.typography} font size, else {@code fallback}. */
    public static float explicitFontSize(SceneReader s, TableReader typography, int index, float fallback) {
        final int tr = typography != null ? s.rowOf(typography, index) : -1;
        if (tr < 0 || !typography.isExplicit(tr, NvTables.Typography.FONT_SIZE)) return fallback;
        final float size = finite(typography.f32(tr, NvTables.Typography.FONT_SIZE), fallback);
        return size > 0f ? size : fallback;
    }

    /** Centerline stroke geometry for a layout-neutral CSS {@code outline} + {@code outline-offset}. */
    public static final class OutlineShape { public float x, y, width, height, radius, strokeWidth; }

    /**
     * Computes centerline stroke geometry for a layout-neutral CSS {@code outline} +
     * {@code outline-offset} around border box {@code (x, y, w, h)} with {@code borderRadius},
     * matching Rust {@code OutlineOuterBox::compute} and C++ {@code nv::host::outline_stroke_shape}.
     * Populates {@code out} and returns {@code true} iff visible, finite, and non-collapsed.
     */
    public static boolean computeOutline(
            float x, float y, float w, float h, float borderRadius,
            float outlineWidth, float outlineOffset, OutlineShape out) {
        if (!Float.isFinite(x) || !Float.isFinite(y) || !Float.isFinite(w) || !Float.isFinite(h)
                || !(w > 0f) || !(h > 0f) || !Float.isFinite(outlineWidth) || !(outlineWidth > 0f)) {
            return false;
        }
        final float off = Float.isFinite(outlineOffset) ? outlineOffset : 0f;
        final float outset = off + outlineWidth;
        final float mid = off + 0.5f * outlineWidth;
        final float ox = x - mid;
        final float oy = y - mid;
        final float sw = w + 2f * mid;
        final float sh = h + 2f * mid;
        if (!Float.isFinite(outset) || !Float.isFinite(x - outset) || !Float.isFinite(y - outset)
                || !Float.isFinite(w + 2f * outset) || !Float.isFinite(h + 2f * outset)
                || !Float.isFinite(mid) || !Float.isFinite(ox) || !Float.isFinite(oy)
                || !Float.isFinite(sw) || !Float.isFinite(sh) || !(sw > 0f) || !(sh > 0f)) {
            return false;
        }
        final float br = Float.isFinite(borderRadius) && borderRadius > 0f
                ? Math.min(borderRadius, 0.5f * Math.min(w, h))
                : 0f;
        final float sr = br > 0f ? Math.min(Math.max(0f, br + mid), 0.5f * Math.min(sw, sh)) : 0f;
        if (!Float.isFinite(sr)) return false;
        out.x = ox;
        out.y = oy;
        out.width = sw;
        out.height = sh;
        out.radius = sr;
        out.strokeWidth = outlineWidth;
        return true;
    }

    private static final int[] TYPO_DEFAULTS = NvTables.Typography.defaults();
    public static final int DEFAULT_COLOR = NvTables.Typography.COLOR.extract(TYPO_DEFAULTS[NvTables.Typography.COLOR.word]);
    public static final float DEFAULT_FONT_SIZE =
            Float.intBitsToFloat(NvTables.Typography.FONT_SIZE.extract(TYPO_DEFAULTS[NvTables.Typography.FONT_SIZE.word]));
    public static final int DEFAULT_FONT_WEIGHT =
            NvTables.Typography.FONT_WEIGHT.extract(TYPO_DEFAULTS[NvTables.Typography.FONT_WEIGHT.word]);
    private static final int COLOR_BIT = NvTables.Typography.COLOR.explicitMask();
    private static final int FONT_SIZE_BIT = NvTables.Typography.FONT_SIZE.explicitMask();
    private static final int LETTER_SPACING_BIT = NvTables.Typography.LETTER_SPACING.explicitMask();
    private static final int FONT_WEIGHT_BIT = NvTables.Typography.FONT_WEIGHT.explicitMask();
    private static final int FONT_STYLE_BIT = NvTables.Typography.FONT_STYLE.explicitMask();
    private static final int TEXT_ALIGN_BIT = NvTables.Typography.TEXT_ALIGN.explicitMask();
    private static final int TEXT_TRANSFORM_BIT = NvTables.Typography.TEXT_TRANSFORM.explicitMask();
    private static final int USER_SELECT_BIT = NvTables.Typography.USER_SELECT.explicitMask();
    private static final int FONT_FAMILY_BIT = NvTables.Typography.FONT_FAMILY.explicitMask();
    private static final int FONT_VARIATIONS_BIT = NvTables.Typography.FONT_VARIATIONS.explicitMask();
    private static final int FONT_FEATURES_BIT = NvTables.Typography.FONT_FEATURES.explicitMask();
    private static final int TEXT_DECORATION_BIT = NvTables.Typography.TEXT_DECORATION.explicitMask();
    private static final int TEXT_DECORATION_STYLE_BIT = NvTables.Typography.TEXT_DECORATION_STYLE.explicitMask();
    private static final int STYLE_FIELDS = COLOR_BIT | FONT_SIZE_BIT | LETTER_SPACING_BIT
            | FONT_FAMILY_BIT | FONT_WEIGHT_BIT | FONT_STYLE_BIT | TEXT_ALIGN_BIT | USER_SELECT_BIT
            | FONT_VARIATIONS_BIT | FONT_FEATURES_BIT | TEXT_DECORATION_BIT | TEXT_DECORATION_STYLE_BIT;

    /** True when node {@code index} listens for {@code scrollEvent} (`NvAbi.SCROLL_EVENT_*`) and is not disabled. */
    public static boolean wantsScrollEvent(SceneReader s, Tables t, int index, int scrollEvent) {
        if (t.scroll == null || disabled(s, t, index)) return false;
        final int r = s.rowOf(t.scroll, index);
        return r >= 0 && (t.scroll.events(r, NvTables.Scroll.EVENTS_WORD) & (1 << scrollEvent)) != 0;
    }

    /** True when node {@code index} has {@code Scroll::paging} enabled. */
    public static boolean scrollPaging(SceneReader s, Tables t, int index) {
        if (t.scroll == null) return false;
        final int r = s.rowOf(t.scroll, index);
        return r >= 0 && t.scroll.bool(r, NvTables.Scroll.PAGING);
    }

    /** Nearest viewport-multiple paging snap offset along one axis, clamped to {@code [0, max(0, content - viewport)]}. */
    public static float pagingSnapAxis(float offset, float viewport, float content) {
        if (!Float.isFinite(offset) || !Float.isFinite(viewport) || !Float.isFinite(content) || !(viewport > 1e-4f)) {
            return Float.isFinite(offset) && offset > 0f ? offset : 0f;
        }
        final float maxScroll = Math.max(0f, content - viewport);
        if (maxScroll <= 0.5f) return 0f;
        final float clamped = Math.max(0f, Math.min(offset, maxScroll));
        final float snapped = (float) (Math.floor((double) clamped / viewport + 0.5) * viewport);
        return Math.max(0f, Math.min(snapped, maxScroll));
    }

    /**
     * Computes a bounded speculative prepare rect {@code [x, y, width, height]} (dp) ahead of a fling
     * along axes with non-zero velocity ({@code velX} / {@code velY} in dp/s along the scroll-offset
     * direction: positive advances toward larger offset). Extends up to 2 viewports ahead per active
     * axis, clamped within {@code [0, content]}, writing into {@code outRect} (length >= 4).
     */
    public static boolean scrollPrepareRect(
            float offsetX, float offsetY, float viewportW, float viewportH,
            float contentW, float contentH, float velX, float velY, float[] outRect) {
        if (outRect == null || outRect.length < 4) return false;
        final float vw = finite(viewportW, 0f), vh = finite(viewportH, 0f);
        final float cw = Math.max(vw, finite(contentW, 0f)), ch = Math.max(vh, finite(contentH, 0f));
        if (!(vw > 0f) || !(vh > 0f) || !(cw > 0f) || !(ch > 0f)) return false;
        final float ox = Math.max(0f, Math.min(finite(offsetX, 0f), Math.max(0f, cw - vw)));
        final float oy = Math.max(0f, Math.min(finite(offsetY, 0f), Math.max(0f, ch - vh)));
        final float vx = finite(velX, 0f), vy = finite(velY, 0f);
        final float lx = vx != 0f ? Math.min(2f * vw, Math.max(vw, Math.abs(vx) * 0.25f)) : 0f;
        final float ly = vy != 0f ? Math.min(2f * vh, Math.max(vh, Math.abs(vy) * 0.25f)) : 0f;
        final float rx0 = vx < 0f ? Math.max(0f, ox - lx) : ox;
        final float rx1 = vx > 0f ? Math.min(cw, ox + vw + lx) : Math.min(cw, ox + vw);
        final float ry0 = vy < 0f ? Math.max(0f, oy - ly) : oy;
        final float ry1 = vy > 0f ? Math.min(ch, oy + vh + ly) : Math.min(ch, oy + vh);
        final float rw = rx1 - rx0, rh = ry1 - ry0;
        if (!(rw > 0f) || !(rh > 0f)) return false;
        if (!((ox - rx0) > 0.5f || (rx1 - (ox + vw)) > 0.5f || (oy - ry0) > 0.5f || (ry1 - (oy + vh)) > 0.5f)) {
            return false;
        }
        outRect[0] = rx0;
        outRect[1] = ry0;
        outRect[2] = rw;
        outRect[3] = rh;
        return true;
    }

    /** Resolves inherited {@code nv.typography.color} using pre-resolved {@code typo} (or {@link #DEFAULT_COLOR}). */
    public static int resolveInheritedColor(SceneReader scene, TableReader typo, int nodeIndex) {
        if (scene == null || typo == null || nodeIndex <= 0) return DEFAULT_COLOR;
        for (int i = nodeIndex, steps = 0; i > 0 && steps < scene.nodeCapacity(); steps++) {
            final int row = scene.rowOf(typo, i);
            if (row >= 0 && (typo.explicitMask(row) & COLOR_BIT) != 0) {
                return typo.color(row, NvTables.Typography.COLOR);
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
        public int fontFamily;
        public int fontVariations;
        public int fontFeatures;
        public int textDecoration;
        public int textDecorationStyle;

        /**
         * Resolves node {@code index}'s style by walking at most {@code nodeCapacity} ancestors (a
         * corrupt parent cycle cannot hang); returns {@code this}.
         */
        public TextStyle resolve(SceneReader s, Tables t, int index) {
            return resolve(s, t != null ? t.typography : null, index);
        }

        /** Resolves node {@code index}'s style using a pre-resolved {@code nv.typography} table. */
        public TextStyle resolve(SceneReader s, TableReader ty, int index) {
            color = DEFAULT_COLOR; fontSize = DEFAULT_FONT_SIZE; hasFontSize = false; letterSpacing = 0f;
            fontWeight = DEFAULT_FONT_WEIGHT; italic = false;
            align = NvTables.Values.TextAlign.START; userSelect = NvTables.Values.UserSelect.AUTO;
            fontFamily = 0; fontVariations = 0; fontFeatures = 0; textDecoration = 0;
            textDecorationStyle = NvTables.Values.TextDecorationStyle.SOLID;
            if (s == null || index <= 0) return this;
            int pending = STYLE_FIELDS;
            for (int i = index, steps = 0; ty != null && i > 0 && pending != 0 && steps < s.nodeCapacity(); steps++) {
                final int r = s.rowOf(ty, i);
                if (r >= 0) {
                    final int set = ty.explicitMask(r) & pending;
                    if ((set & COLOR_BIT) != 0) color = ty.color(r, NvTables.Typography.COLOR);
                    if ((set & FONT_SIZE_BIT) != 0) {
                        final float size = ty.f32(r, NvTables.Typography.FONT_SIZE);
                        if (size > 0f && Float.isFinite(size)) {
                            fontSize = size;
                            hasFontSize = true;
                        } else {
                            fontSize = DEFAULT_FONT_SIZE;
                        }
                    }
                    if ((set & LETTER_SPACING_BIT) != 0) {
                        final float ls = ty.f32(r, NvTables.Typography.LETTER_SPACING);
                        letterSpacing = Float.isFinite(ls) ? ls : 0f;
                    }
                    if ((set & FONT_WEIGHT_BIT) != 0) fontWeight = ty.u32(r, NvTables.Typography.FONT_WEIGHT);
                    if ((set & FONT_STYLE_BIT) != 0) {
                        italic = ty.u32(r, NvTables.Typography.FONT_STYLE) != NvTables.Values.FontStyle.NORMAL;
                    }
                    if ((set & TEXT_ALIGN_BIT) != 0) align = ty.u32(r, NvTables.Typography.TEXT_ALIGN);
                    if ((set & USER_SELECT_BIT) != 0) userSelect = ty.u32(r, NvTables.Typography.USER_SELECT);
                    if ((set & FONT_FAMILY_BIT) != 0) fontFamily = ty.u32(r, NvTables.Typography.FONT_FAMILY);
                    if ((set & FONT_VARIATIONS_BIT) != 0) fontVariations = ty.u32(r, NvTables.Typography.FONT_VARIATIONS);
                    if ((set & FONT_FEATURES_BIT) != 0) fontFeatures = ty.u32(r, NvTables.Typography.FONT_FEATURES);
                    if ((set & TEXT_DECORATION_BIT) != 0) textDecoration = ty.u32(r, NvTables.Typography.TEXT_DECORATION);
                    if ((set & TEXT_DECORATION_STYLE_BIT) != 0) textDecorationStyle = ty.u32(r, NvTables.Typography.TEXT_DECORATION_STYLE);
                    pending &= ~set;
                }
                final int parent = s.parent(i);
                i = parent == 0 ? 0 : s.resolve(parent);
            }
            return this;
        }
    }
}
