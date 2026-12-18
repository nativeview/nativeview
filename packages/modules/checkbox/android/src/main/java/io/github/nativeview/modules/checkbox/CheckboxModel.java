package io.github.nativeview.modules.checkbox;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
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
