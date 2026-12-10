package io.github.nativeview.modules.textinput;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

final class NvTextInputSelectionTest {
    @Test
    void utf8AndUtf16ConversionsHandleMultibyteEmojiAndSurrogateClamping() {
        // "a" (1B / 1u16), "é" (2B / 1u16), "漢" (3B / 1u16), "😀" (4B / 2u16), "b" (1B / 1u16)
        // UTF-8 offsets: a=0..1, é=1..3, 漢=3..6, 😀=6..10, b=10..11
        // UTF-16 offsets: a=0..1, é=1..2, 漢=2..3, 😀=3..5, b=5..6
        final String s = "a\u00E9\u6F22\uD83D\uDE00b";
        assertEquals(6, s.length());

        // Exact scalar boundaries UTF-8 -> UTF-16
        assertEquals(0, NvTextInputSelection.utf8ByteToUtf16Offset(s, 0));
        assertEquals(1, NvTextInputSelection.utf8ByteToUtf16Offset(s, 1));
        assertEquals(2, NvTextInputSelection.utf8ByteToUtf16Offset(s, 3));
        assertEquals(3, NvTextInputSelection.utf8ByteToUtf16Offset(s, 6));
        assertEquals(5, NvTextInputSelection.utf8ByteToUtf16Offset(s, 10));
        assertEquals(6, NvTextInputSelection.utf8ByteToUtf16Offset(s, 11));

        // Mid-codepoint UTF-8 offsets floor down to scalar start
        assertEquals(1, NvTextInputSelection.utf8ByteToUtf16Offset(s, 2)); // inside "é"
        assertEquals(2, NvTextInputSelection.utf8ByteToUtf16Offset(s, 4)); // inside "漢"
        assertEquals(2, NvTextInputSelection.utf8ByteToUtf16Offset(s, 5)); // inside "漢"
        assertEquals(3, NvTextInputSelection.utf8ByteToUtf16Offset(s, 7)); // inside "😀"
        assertEquals(3, NvTextInputSelection.utf8ByteToUtf16Offset(s, 8)); // inside "😀"
        assertEquals(3, NvTextInputSelection.utf8ByteToUtf16Offset(s, 9)); // inside "😀"

        // Out-of-bounds & unsigned u32 max clamp to text.length()
        assertEquals(6, NvTextInputSelection.utf8ByteToUtf16Offset(s, 12));
        assertEquals(6, NvTextInputSelection.utf8ByteToUtf16Offset(s, 9999));
        assertEquals(6, NvTextInputSelection.utf8ByteToUtf16Offset(s, 0xFFFFFFFF));

        // Exact boundaries UTF-16 -> UTF-8
        assertEquals(0, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 0));
        assertEquals(1, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 1));
        assertEquals(3, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 2));
        assertEquals(6, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 3));
        assertEquals(10, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 5));
        assertEquals(11, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 6));

        // Mid-surrogate trailing code unit (index 4 is low surrogate of "😀") floors to byte 6
        assertEquals(6, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 4));

        // Negative & past-end UTF-16 offsets clamp safely
        assertEquals(0, NvTextInputSelection.utf16OffsetToUtf8Byte(s, -5));
        assertEquals(11, NvTextInputSelection.utf16OffsetToUtf8Byte(s, 100));

        // clampUtf16Boundary snaps off trailing surrogates without disturbing valid positions
        assertEquals(0, NvTextInputSelection.clampUtf16Boundary(s, -1));
        assertEquals(3, NvTextInputSelection.clampUtf16Boundary(s, 3));
        assertEquals(3, NvTextInputSelection.clampUtf16Boundary(s, 4));
        assertEquals(5, NvTextInputSelection.clampUtf16Boundary(s, 5));
        assertEquals(6, NvTextInputSelection.clampUtf16Boundary(s, 99));

        // Empty and null safety
        assertEquals(0, NvTextInputSelection.utf8ByteToUtf16Offset("", 5));
        assertEquals(0, NvTextInputSelection.utf8ByteToUtf16Offset(null, 5));
        assertEquals(0, NvTextInputSelection.utf16OffsetToUtf8Byte("", 5));
        assertEquals(0, NvTextInputSelection.utf16OffsetToUtf8Byte(null, 5));

        // Lone surrogate counts as 3 UTF-8 bytes (matching Utf8.wellFormed U+FFFD replacement)
        final String lone = "a\uD83Db";
        assertEquals(1, NvTextInputSelection.utf16OffsetToUtf8Byte(lone, 1));
        assertEquals(4, NvTextInputSelection.utf16OffsetToUtf8Byte(lone, 2));
        assertEquals(5, NvTextInputSelection.utf16OffsetToUtf8Byte(lone, 3));
    }

    @Test
    void selectionGenTrackerSuppressesEchoHandlesDirectionAndReplaysDeferred() {
        final String text = "a\uD83D\uDE00bc"; // bytes: a=0..1, 😀=1..5, b=5..6, c=6..7; u16: a=0..1, 😀=1..3, b=3..4, c=4..5
        final NvTextInputSelection tracker = new NvTextInputSelection();
        final int[] u16 = new int[2];
        final int[] u8 = new int[2];

        // selectionGen == 0 is host-owned
        assertFalse(tracker.appPublished(text, 1, 5, 0, u16));
        assertEquals(0, tracker.lastSelectionGen());

        // Bumping selectionGen to 1 applies backward directional selection (anchor=6 -> u16 4, focus=2 mid-emoji -> u16 1)
        assertTrue(tracker.appPublished(text, 6, 2, 1, u16));
        assertEquals(4, u16[0]);
        assertEquals(1, u16[1]);
        assertEquals(1, tracker.lastSelectionGen());
        // Baseline stores clamped canonical UTF-8 (6, 1) so platform echo at (4, 1) is suppressed
        assertEquals(6, tracker.lastAnchorUtf8());
        assertEquals(1, tracker.lastFocusUtf8());
        assertFalse(tracker.onUserSelection(text, 4, 1, false, u8));

        // Unchanged selectionGen does not reapply
        assertFalse(tracker.appPublished(text, 0, 0, 1, u16));

        // User moves selection while composing -> suppressed
        assertFalse(tracker.onUserSelection(text, 3, 5, true, u8));
        assertEquals(6, tracker.lastAnchorUtf8());
        assertEquals(1, tracker.lastFocusUtf8());

        // User moves selection outside composition -> emits directional UTF-8 offsets
        assertTrue(tracker.onUserSelection(text, 5, 3, false, u8));
        assertEquals(7, u8[0]);
        assertEquals(5, u8[1]);
        // Duplicate user selection is suppressed
        assertFalse(tracker.onUserSelection(text, 5, 3, false, u8));

        // Transitioning selectionGen 1 -> 0 -> 1 re-arms generation 1
        assertFalse(tracker.appPublished(text, 0, 0, 0, u16));
        assertEquals(0, tracker.lastSelectionGen());
        assertTrue(tracker.appPublished(text, 1, 5, 1, u16));
        assertEquals(1, u16[0]);
        assertEquals(3, u16[1]);

        // Deferred selection during IME composition replays once composition cancels
        tracker.deferAppSelection(5, 7, 1); // same gen -> ignored
        assertFalse(tracker.hasPendingSelection());
        tracker.deferAppSelection(5, 7, 2);
        assertTrue(tracker.hasPendingSelection());
        assertEquals(1, tracker.lastSelectionGen());
        assertTrue(tracker.replayPendingSelection(text, u16));
        assertFalse(tracker.hasPendingSelection());
        assertEquals(2, tracker.lastSelectionGen());
        assertEquals(3, u16[0]);
        assertEquals(5, u16[1]);
        // Echo of replayed selection is suppressed
        assertFalse(tracker.onUserSelection(text, 3, 5, false, u8));

        tracker.reset();
        assertEquals(0, tracker.lastSelectionGen());
        assertFalse(tracker.hasLastSelection());
        assertFalse(tracker.hasPendingSelection());
    }

    @Test
    void consumePendingGenOnUserEditMarksDeferredGenerationApplied() {
        final String text = "hello world";
        final NvTextInputSelection tracker = new NvTextInputSelection();
        final int[] u16 = new int[2];

        // Without anything pending, a user edit keeps the current generation.
        assertTrue(tracker.appPublished(text, 1, 1, 1, u16));
        tracker.consumePendingGenOnUserEdit();
        assertEquals(1, tracker.lastSelectionGen());

        // App publishes gen 2 during IME composition -> deferred; the IME commit supersedes it.
        tracker.deferAppSelection(3, 3, 2);
        assertTrue(tracker.hasPendingSelection());
        assertEquals(1, tracker.lastSelectionGen());
        tracker.consumePendingGenOnUserEdit();
        assertFalse(tracker.hasPendingSelection());
        assertEquals(2, tracker.lastSelectionGen());
        assertFalse(tracker.replayPendingSelection(text, u16), "consumed generation must not replay");

        // The next frame still carrying gen 2 must not yank the caret back to (3, 3).
        assertFalse(tracker.appPublished(text, 3, 3, 2, u16));
        // A fresh generation applies normally.
        assertTrue(tracker.appPublished(text, 4, 6, 3, u16));
        assertEquals(4, u16[0]);
        assertEquals(6, u16[1]);

        // selectionGen == 0 during composition hands selection back to the host and drops pending.
        tracker.deferAppSelection(2, 2, 4);
        tracker.deferAppSelection(0, 0, 0);
        assertFalse(tracker.hasPendingSelection());
        assertEquals(0, tracker.lastSelectionGen());
        tracker.consumePendingGenOnUserEdit();
        assertEquals(0, tracker.lastSelectionGen(), "nothing pending -> stays host-owned");
        // Generation 4 re-arms after the reset to host-owned.
        assertTrue(tracker.appPublished(text, 2, 2, 4, u16));
    }
}
