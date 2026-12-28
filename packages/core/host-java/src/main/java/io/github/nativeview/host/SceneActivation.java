package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvTables;

/**
 * Zero-allocation interactive activation-control classification shared by Android Views and
 * Jetpack Compose, matching {@code nativeview_engine::is_interactive_activation_target}.
 */
public final class SceneActivation {
    private SceneActivation() {}

    /** {@code true} when {@code role} ({@code NvTables.Values.AriaRole.*}) activates on Enter/Space. */
    public static boolean isInteractiveRole(int role) {
        switch (role) {
            case NvTables.Values.AriaRole.BUTTON:
            case NvTables.Values.AriaRole.LINK:
            case NvTables.Values.AriaRole.SWITCH:
            case NvTables.Values.AriaRole.CHECKBOX:
            case NvTables.Values.AriaRole.RADIO:
            case NvTables.Values.AriaRole.SLIDER:
            case NvTables.Values.AriaRole.TAB:
            case NvTables.Values.AriaRole.MENU_ITEM:
            case NvTables.Values.AriaRole.OPTION:
            case NvTables.Values.AriaRole.TREE_ITEM:
            case NvTables.Values.AriaRole.COMBO_BOX:
                return true;
            default:
                return false;
        }
    }

    /** {@code true} when live node {@code index} is an enabled, non-inert, non-text activation target. */
    public static boolean isInteractiveActivationIndex(SceneReader s, SceneSemantics.Tables t, int index) {
        if (s == null || t == null || index <= 0 || !s.isLive(index)) return false;
        if (SceneSemantics.disabled(s, t, index) || isSubtreeInert(s, t, index)) return false;
        if (t.interaction != null) {
            final int ir = s.rowOf(t.interaction, index);
            if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.CAPTURES_TEXT_KEYS)) return false;
        }
        if (t.accessibility != null) {
            final int ar = s.rowOf(t.accessibility, index);
            if (ar >= 0 && isInteractiveRole(t.accessibility.u32Or(ar, NvTables.Accessibility.ROLE, -1))) return true;
        }
        return SceneSemantics.hasPressEvent(s, t, index);
    }

    private static boolean isSubtreeInert(SceneReader s, SceneSemantics.Tables t, int index) {
        if (t.interaction == null) return false;
        for (int i = index, steps = 0; i > 0 && steps < s.nodeCapacity(); steps++) {
            final int ir = s.rowOf(t.interaction, i);
            if (ir >= 0 && t.interaction.bool(ir, NvTables.Interaction.INERT)) return true;
            if (i == SceneSemantics.ROOT_INDEX) break;
            final int p = s.parent(i);
            i = p == 0 ? 0 : s.resolve(p);
        }
        return false;
    }
}
