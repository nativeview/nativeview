package io.github.nativeview.modules.checkbox;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.SceneSemantics;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.host.generated.NvTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxPolicy;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables;
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState;

/**
 * Pure Java row decoder and policy helpers for {@code nv.checkbox} shared by Android Views
 * ({@link NvCheckboxAndroidComponent}) and Jetpack Compose ({@code NvCheckboxComposeComponent}).
 */
public final class CheckboxModel {
    public static final float DISABLED_OPACITY = 0.5f;

    private final int state;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    private CheckboxModel(int state, boolean disabled, String label, boolean hasTint, int tintRgba) {
        this.state = state;
        this.disabled = disabled;
        this.label = label;
        this.hasTint = hasTint;
        this.tintRgba = tintRgba;
    }

    /** Clamps a raw wire {@code CheckboxState} discriminant to a valid tri-state constant. */
    public static int clampState(int raw) {
        if (raw == CheckboxState.CHECKED || raw == CheckboxState.INDETERMINATE) {
            return raw;
        }
        return CheckboxState.UNCHECKED;
    }

    /** Returns the resolved active accent color (packed engine RGBA) from {@code tint} or policy. */
    public static int accentRgba(boolean hasTint, int tintRgba) {
        return hasTint ? tintRgba : (int) NvCheckboxPolicy.CHECKBOX_ACCENT_RGBA;
    }

    /** Default box size in logical dp from generated {@link NvCheckboxPolicy}. */
    public static float defaultBoxSizeDp() {
        return (float) NvCheckboxPolicy.CHECKBOX_BOX_SIZE_PX;
    }

    /** Default corner radius in logical dp from generated {@link NvCheckboxPolicy}. */
    public static float defaultCornerRadiusDp() {
        return (float) NvCheckboxPolicy.CHECKBOX_RADIUS_PX;
    }

    /** Default unchecked border width in logical dp from generated {@link NvCheckboxPolicy}. */
    public static float defaultBorderWidthDp() {
        return (float) NvCheckboxPolicy.CHECKBOX_BORDER_PX;
    }

    /** Default unchecked interior fill RGBA word from generated {@link NvCheckboxPolicy}. */
    public static int defaultFillRgba() {
        return (int) NvCheckboxPolicy.CHECKBOX_FILL_RGBA;
    }

    /** Default disabled muted RGBA word from generated {@link NvCheckboxPolicy}. */
    public static int defaultDisabledRgba() {
        return (int) NvCheckboxPolicy.CHECKBOX_DISABLED_RGBA;
    }

    /** Decodes the {@code nv.checkbox} row for {@code nodeIndex}, or {@code null} if absent. */
    public static CheckboxModel decode(SceneReader scene, TableReader table, int nodeIndex) {
        if (scene == null || table == null || nodeIndex <= 0) return null;
        final int row = scene.rowOf(table, nodeIndex);
        if (row < 0) return null;
        final int state = clampState(table.u32(row, NvCheckboxTables.Checkbox.STATE));
        final boolean disabled = table.bool(row, NvCheckboxTables.Checkbox.DISABLED);
        final String label = scene.text(table, row, NvCheckboxTables.Checkbox.LABEL);
        final boolean hasTint = table.isPresent(row, NvCheckboxTables.Checkbox.TINT);
        final int tintRgba = hasTint ? table.color(row, NvCheckboxTables.Checkbox.TINT) : 0;
        return new CheckboxModel(state, disabled, label != null ? label : "", hasTint, tintRgba);
    }

    /**
     * Returns {@code true} when {@code nodeIndex} owns at least one visual child that should defer
     * standalone checkbox rendering, skipping inline, hoisted, and {@code display:none} children.
     */
    public static boolean hasVisualChildren(
            SceneReader scene, int nodeIndex, TableReader layoutTable) {
        if (scene == null || nodeIndex <= 0) return false;
        final int count = scene.childCount(nodeIndex);
        for (int k = 0; k < count; k++) {
            final int childId = scene.childId(nodeIndex, k);
            final int childIdx = scene.resolve(childId);
            if (childIdx <= 0 || !scene.isLive(childIdx)) continue;
            if (isNonVisualChild(scene, childIdx, layoutTable)) continue;
            return true;
        }
        return false;
    }

    private static boolean isNonVisualChild(
            SceneReader scene, int childIdx, TableReader layoutTable) {
        if (scene.isInline(childIdx) || SceneSemantics.isHoisted(scene, childIdx)) return true;
        if (SceneSemantics.displayNone(scene, childIdx)) return true;
        if (layoutTable != null) {
            final int layoutRow = scene.rowOf(layoutTable, childIdx);
            if (layoutRow >= 0
                    && layoutTable.u32(layoutRow, NvTables.Layout.DISPLAY) == NvTables.Values.Display.NONE) {
                return true;
            }
        }
        return false;
    }

    public int state() {
        return state;
    }

    public boolean isChecked() {
        return state == CheckboxState.CHECKED;
    }

    public boolean isIndeterminate() {
        return state == CheckboxState.INDETERMINATE;
    }

    public boolean disabled() {
        return disabled;
    }

    public String label() {
        return label;
    }

    public boolean hasTint() {
        return hasTint;
    }

    public int tintRgba() {
        return tintRgba;
    }
}
