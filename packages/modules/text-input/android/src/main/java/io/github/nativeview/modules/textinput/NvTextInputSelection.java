package io.github.nativeview.modules.textinput;

/**
 * Allocation-free UTF-8 byte &harr; UTF-16 code-unit offset conversions and per-node controlled
 * selection state machine for {@code nv.text_input}, shared by Android Views
 * ({@link NvTextInputAndroidComponent}) and Jetpack Compose
 * ({@code NvTextInputComposeComponent}).
 *
 * <p>Coordinates use canonical directional UTF-8 byte offsets ({@code anchor = selection_start},
 * {@code focus = selection_end}). {@code selectionGen == 0} is host-owned; advancing
 * {@code selectionGen} to a new non-zero value commands the host to apply the clamped selection
 * atomically after any {@code value}/{@code valueGen} sync while suppressing echo loops.
 */
public final class NvTextInputSelection {
    /**
     * Sentinel written into {@code payload[2]} on {@code TextInput.Event.SELECTION_CHANGE} and
     * {@code TextInput.Event.CHANGE} when {@code payload[0..1]} carry an explicit selection
     * ({@code [anchor_utf8, focus_utf8, 1, 0, 0, 0]}). Matches Rust
     * {@code TEXT_INPUT_EVENT_SELECTION_PRESENT}.
     */
    public static final int SELECTION_PRESENT = 1;

    private int lastSelectionGen;
    private boolean hasLastSelection;
    private int lastAnchorUtf8;
    private int lastFocusUtf8;
    private boolean hasPendingSelection;
    private int pendingAnchorUtf8;
    private int pendingFocusUtf8;
    private int pendingSelectionGen;

    /**
     * Clamps {@code utf16Offset} into {@code [0, text.length()]} and floors down by 1 if it lands
     * on the trailing surrogate of a valid UTF-16 surrogate pair.
     */
    public static int clampUtf16Boundary(CharSequence text, int utf16Offset) {
        if (text == null || utf16Offset <= 0) {
            return 0;
        }
        final int n = text.length();
        if (utf16Offset >= n) {
            return n;
        }
        if (Character.isLowSurrogate(text.charAt(utf16Offset))
                && Character.isHighSurrogate(text.charAt(utf16Offset - 1))) {
            return utf16Offset - 1;
        }
        return utf16Offset;
    }

    /**
     * Converts an unsigned 32-bit UTF-8 byte offset in {@code text} to a UTF-16 code-unit offset
     * with zero allocations, matching Rust {@code utf8_byte_to_utf16_offset}.
     *
     * <p>Out-of-bounds offsets clamp to {@code text.length()}; mid-codepoint offsets floor down to
     * the start of the enclosing Unicode scalar value so surrogate pairs are never split.
     */
    public static int utf8ByteToUtf16Offset(CharSequence text, int utf8ByteOffset) {
        if (text == null) {
            return 0;
        }
        final int n = text.length();
        final long target = utf8ByteOffset & 0xFFFFFFFFL;
        if (n == 0 || target == 0L) {
            return 0;
        }
        long bytePos = 0L;
        int u16Pos = 0;
        while (u16Pos < n) {
            final char c = text.charAt(u16Pos);
            final int stepU16;
            final int stepUtf8;
            if (c < 0x80) {
                stepU16 = 1;
                stepUtf8 = 1;
            } else if (c < 0x800) {
                stepU16 = 1;
                stepUtf8 = 2;
            } else if (Character.isHighSurrogate(c)
                    && u16Pos + 1 < n
                    && Character.isLowSurrogate(text.charAt(u16Pos + 1))) {
                stepU16 = 2;
                stepUtf8 = 4;
            } else {
                stepU16 = 1;
                stepUtf8 = 3;
            }
            if (bytePos + stepUtf8 > target) {
                return u16Pos;
            }
            bytePos += stepUtf8;
            u16Pos += stepU16;
            if (bytePos == target) {
                return u16Pos;
            }
        }
        return n;
    }

    /**
     * Converts a UTF-16 code-unit offset in {@code text} to a UTF-8 byte offset with zero
     * allocations, matching Rust {@code utf16_offset_to_utf8_byte}.
     *
     * <p>If {@code utf16Offset} lands on the trailing surrogate of a 2-unit UTF-16 surrogate pair,
     * clamps down to the start byte of that scalar value. Negative offsets clamp to {@code 0};
     * out-of-bounds offsets clamp to the full UTF-8 byte length. Lone surrogates count as 3 bytes
     * (matching {@link io.github.nativeview.host.Utf8#wellFormed} U+FFFD replacement).
     */
    public static int utf16OffsetToUtf8Byte(CharSequence text, int utf16Offset) {
        if (text == null || utf16Offset <= 0) {
            return 0;
        }
        final int n = text.length();
        if (n == 0) {
            return 0;
        }
        final int target = Math.min(utf16Offset, n);
        int bytePos = 0;
        int u16Pos = 0;
        while (u16Pos < n) {
            if (u16Pos >= target) {
                return bytePos;
            }
            final char c = text.charAt(u16Pos);
            final int stepU16;
            final int stepUtf8;
            if (c < 0x80) {
                stepU16 = 1;
                stepUtf8 = 1;
            } else if (c < 0x800) {
                stepU16 = 1;
                stepUtf8 = 2;
            } else if (Character.isHighSurrogate(c)
                    && u16Pos + 1 < n
                    && Character.isLowSurrogate(text.charAt(u16Pos + 1))) {
                stepU16 = 2;
                stepUtf8 = 4;
            } else {
                stepU16 = 1;
                stepUtf8 = 3;
            }
            if (u16Pos + stepU16 > target) {
                return bytePos;
            }
            u16Pos += stepU16;
            bytePos += stepUtf8;
        }
        return bytePos;
    }

    public int lastSelectionGen() {
        return lastSelectionGen;
    }

    public boolean hasLastSelection() {
        return hasLastSelection;
    }

    public int lastAnchorUtf8() {
        return lastAnchorUtf8;
    }

    public int lastFocusUtf8() {
        return lastFocusUtf8;
    }

    public boolean hasPendingSelection() {
        return hasPendingSelection;
    }

    public int pendingSelectionGen() {
        return pendingSelectionGen;
    }

    /**
     * Records a controlled selection received while IME composition is active without advancing
     * {@link #lastSelectionGen()} until composition finishes or cancels.
     */
    public void deferAppSelection(int anchorUtf8, int focusUtf8, int selectionGen) {
        if (selectionGen == 0) {
            clearPendingSelection();
            lastSelectionGen = 0;
            return;
        }
        if (selectionGen == lastSelectionGen) {
            return;
        }
        pendingAnchorUtf8 = anchorUtf8;
        pendingFocusUtf8 = focusUtf8;
        pendingSelectionGen = selectionGen;
        hasPendingSelection = true;
    }

    private void clearPendingSelection() {
        hasPendingSelection = false;
        pendingAnchorUtf8 = 0;
        pendingFocusUtf8 = 0;
        pendingSelectionGen = 0;
    }

    /**
     * Drops a deferred selection command superseded by a committing user / IME edit while marking
     * its {@code selectionGen} as consumed, so the next frame still carrying that generation does
     * not yank the caret back to the stale pre-commit offsets.
     */
    public void consumePendingGenOnUserEdit() {
        if (hasPendingSelection) {
            lastSelectionGen = pendingSelectionGen;
        }
        clearPendingSelection();
    }

    /**
     * Decides whether a controlled selection sync should be applied to {@code text}.
     *
     * <p>When {@code selectionGen == 0}, resets {@link #lastSelectionGen()} to {@code 0} and
     * returns {@code false} (host-owned). When {@code selectionGen} advances to a new non-zero
     * value, writes the clamped UTF-16 {@code (anchor, focus)} into {@code outUtf16[0..1]} (when
     * non-null), updates the echo-suppression baseline to the clamped canonical UTF-8 coordinates,
     * and returns {@code true}.
     */
    public boolean appPublished(
            CharSequence text,
            int anchorUtf8,
            int focusUtf8,
            int selectionGen,
            int[] outUtf16) {
        clearPendingSelection();
        if (selectionGen == 0) {
            lastSelectionGen = 0;
            return false;
        }
        if (selectionGen == lastSelectionGen) {
            return false;
        }
        lastSelectionGen = selectionGen;
        final int anchorU16 = utf8ByteToUtf16Offset(text, anchorUtf8);
        final int focusU16 = utf8ByteToUtf16Offset(text, focusUtf8);
        lastAnchorUtf8 = utf16OffsetToUtf8Byte(text, anchorU16);
        lastFocusUtf8 = utf16OffsetToUtf8Byte(text, focusU16);
        hasLastSelection = true;
        if (outUtf16 != null && outUtf16.length >= 2) {
            outUtf16[0] = anchorU16;
            outUtf16[1] = focusU16;
        }
        return true;
    }

    /**
     * Replays a controlled selection deferred during active IME composition once composition ends
     * without emitting a new user edit; returns {@code true} when the widget selection must be set
     * to {@code outUtf16[0..1]}.
     */
    public boolean replayPendingSelection(CharSequence text, int[] outUtf16) {
        if (!hasPendingSelection) {
            return false;
        }
        final int anchor = pendingAnchorUtf8;
        final int focus = pendingFocusUtf8;
        final int gen = pendingSelectionGen;
        clearPendingSelection();
        return appPublished(text, anchor, focus, gen, outUtf16);
    }

    /** Updates the echo-suppression baseline to canonical UTF-8 coordinates. */
    public void recordSelection(int anchorUtf8, int focusUtf8) {
        hasLastSelection = true;
        lastAnchorUtf8 = anchorUtf8;
        lastFocusUtf8 = focusUtf8;
    }

    /** Updates the echo-suppression baseline from UTF-16 code-unit offsets inside {@code text}. */
    public void recordSelectionUtf16(CharSequence text, int anchorU16, int focusU16) {
        recordSelection(
                utf16OffsetToUtf8Byte(text, anchorU16),
                utf16OffsetToUtf8Byte(text, focusU16));
    }

    /**
     * Filters a platform selection callback against active IME composition and echo suppression.
     *
     * <p>Returns {@code true} when the canonical UTF-8 selection changed from the recorded
     * baseline and writes {@code (anchorUtf8, focusUtf8)} into {@code outUtf8[0..1]} (when
     * non-null).
     */
    public boolean onUserSelection(
            CharSequence text,
            int anchorU16,
            int focusU16,
            boolean isComposing,
            int[] outUtf8) {
        if (isComposing) {
            return false;
        }
        final int anchorUtf8 = utf16OffsetToUtf8Byte(text, anchorU16);
        final int focusUtf8 = utf16OffsetToUtf8Byte(text, focusU16);
        if (hasLastSelection && lastAnchorUtf8 == anchorUtf8 && lastFocusUtf8 == focusUtf8) {
            return false;
        }
        hasLastSelection = true;
        lastAnchorUtf8 = anchorUtf8;
        lastFocusUtf8 = focusUtf8;
        if (outUtf8 != null && outUtf8.length >= 2) {
            outUtf8[0] = anchorUtf8;
            outUtf8[1] = focusUtf8;
        }
        return true;
    }

    /** Resets all tracked generation, baseline, and pending selection state. */
    public void reset() {
        lastSelectionGen = 0;
        hasLastSelection = false;
        lastAnchorUtf8 = 0;
        lastFocusUtf8 = 0;
        clearPendingSelection();
    }
}
