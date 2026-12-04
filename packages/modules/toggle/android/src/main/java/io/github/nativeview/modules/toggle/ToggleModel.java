package io.github.nativeview.modules.toggle;

import io.github.nativeview.host.SceneReader;
import io.github.nativeview.host.TableReader;
import io.github.nativeview.modules.toggle.generated.NvToggleTables;

/**
 * Pure-JVM decoded model for an {@code nv.toggle} table row.
 *
 * <p>Carries {@code checked}, {@code disabled}, {@code label}, optional {@code tint}, and the
 * next-state {@link #toggledTargetValue()} ({@code !checked}) so callers can read all toggle
 * semantics in O(1) without traversing fallback visual children.
 */
public final class ToggleModel {
    private final boolean checked;
    private final boolean disabled;
    private final String label;
    private final boolean hasTint;
    private final int tintRgba;

    public ToggleModel(boolean checked, boolean disabled, String label, boolean hasTint, int tintRgba) {
        this.checked = checked;
        this.disabled = disabled;
        this.label = label == null ? "" : label;
        this.hasTint = hasTint;
        this.tintRgba = hasTint ? tintRgba : 0;
    }

    public boolean checked() {
        return checked;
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

    /** Packed RGBA8888 tint word (0 when {@link #hasTint()} is {@code false}). */
    public int tintRgba() {
        return tintRgba;
    }

    /** Target boolean value delivered when the user activates this toggle ({@code !checked}). */
    public boolean toggledTargetValue() {
        return !checked;
    }

    /** Decodes the {@code nv.toggle} row attached to {@code node} in {@code reader}. */
    public static ToggleModel decode(SceneReader reader, int node) {
        if (reader == null) return null;
        return decode(reader, reader.findTable(NvToggleTables.Toggle.KEY), node);
    }

    /** Decodes the {@code nv.toggle} row of {@code node} using an already-resolved {@link TableReader}. */
    public static ToggleModel decode(SceneReader reader, TableReader table, int node) {
        if (reader == null
                || table == null
                || !NvToggleTables.Toggle.KEY.equals(table.key())
                || table.words() < NvToggleTables.Toggle.WORDS) {
            return null;
        }
        final int row = reader.rowOf(table, node);
        if (row < 0) return null;
        final boolean checked = table.bool(row, NvToggleTables.Toggle.CHECKED);
        final boolean disabled = table.bool(row, NvToggleTables.Toggle.DISABLED);
        final String label = reader.text(table, row, NvToggleTables.Toggle.LABEL);
        final boolean hasTint = table.isPresent(row, NvToggleTables.Toggle.TINT);
        final int tintRgba = hasTint ? table.color(row, NvToggleTables.Toggle.TINT) : 0;
        return new ToggleModel(checked, disabled, label, hasTint, tintRgba);
    }
}
