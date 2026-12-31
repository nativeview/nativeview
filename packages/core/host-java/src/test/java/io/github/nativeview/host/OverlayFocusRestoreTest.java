package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;

/**
 * Reference parity tests for {@link OverlayFocusRestore} matching C++ {@code top_layer_policy.cpp}
 * ({@code test_modal_focus_restore}): nested modals, popover inside a modal, removed opener, modal
 * replacing modal, closing nested modals together, re-entrant syncs before settle, and the focus moves of the engine
 * ({@code test_focus_moves_of_the_engine}).
 */
final class OverlayFocusRestoreTest {
    private OverlayFocusRestoreTest() {}

    // Slots: root 1 > opener 2; modal A 3 > 4 > (popover 7 > 8, nested modal B 5 > 6);
    // modal C 9 > 10.
    private static final int OPENER = 2;
    private static final int MODAL_A = 3;
    private static final int A_BTN = 4;
    private static final int MODAL_B = 5;
    private static final int B_BTN = 6;
    private static final int POP = 7;
    private static final int POP_BTN = 8;
    private static final int MODAL_C = 9;
    private static final int C_BTN = 10;

    private static int id(int slot) {
        return (1 << 24) | slot;
    }

    private static SceneReader buildScene(int topmostModalSlot, int removedSlot, int... openSlots) {
        return sceneBuilder(topmostModalSlot, removedSlot, openSlots).attach(new SceneReader());
    }

    /** A scene in which every element takes the focus, except for the one in {@code disabledSlot}. */
    private static PackedSceneBuilder sceneWithout(int disabledSlot, int topmostModalSlot, int removedSlot, int... openSlots) {
        final PackedSceneBuilder b = plainScene(topmostModalSlot, removedSlot, openSlots);
        for (int slot = 1; slot <= C_BTN; slot++) {
            if (slot != removedSlot && slot != disabledSlot) b.focusable(slot);
        }
        return b;
    }

    private static PackedSceneBuilder sceneBuilder(int topmostModalSlot, int removedSlot, int... openSlots) {
        return sceneWithout(0, topmostModalSlot, removedSlot, openSlots);
    }

    private static PackedSceneBuilder plainScene(int topmostModalSlot, int removedSlot, int... openSlots) {
        final PackedSceneBuilder b = new PackedSceneBuilder(12, 1L, 1).rect(1, 0, 0, 400, 300);
        if (removedSlot != OPENER) b.node(OPENER, 1, 10, 10, 80, 30);
        b.node(MODAL_A, 1, 40, 40, 280, 200);
        if (removedSlot != A_BTN) b.node(A_BTN, MODAL_A, 50, 50, 80, 30);
        b.node(MODAL_B, A_BTN, 80, 80, 160, 100);
        b.node(B_BTN, MODAL_B, 90, 90, 80, 30);
        b.node(POP, A_BTN, 160, 60, 100, 60);
        b.node(POP_BTN, POP, 170, 70, 80, 24);
        b.node(MODAL_C, 1, 50, 50, 240, 160);
        b.node(C_BTN, MODAL_C, 60, 60, 80, 30);
        for (int slot : openSlots) {
            final int flags = slot == POP
                    ? NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS
                    : (NvRuntimeAbi.OVERLAY_FLAG_MODAL | NvRuntimeAbi.OVERLAY_FLAG_LIGHT_DISMISS);
            b.overlay(slot, 40, 40, 200, 120, flags, slot == POP ? 1 : 2, 0x8C2A170F, 0);
        }
        if (topmostModalSlot != 0) b.topmostModal(topmostModalSlot);
        return b;
    }

    /** One sync in which the engine moved the focus to {@code targetSlot}; {@code moves} is odd when it asked for it. */
    private static long moved(
            OverlayFocusRestore m, int[] openSlots, int beforeSlot, int afterSlot, int removedSlot, int targetSlot, int moves) {
        return moved(m, openSlots, beforeSlot, afterSlot, removedSlot, 0, targetSlot, moves);
    }

    private static long moved(OverlayFocusRestore m, int[] openSlots, int beforeSlot, int afterSlot, int removedSlot,
            int disabledSlot, int targetSlot, int moves) {
        int modal = 0;
        for (int slot : openSlots) if (slot != POP) modal = slot;
        final SceneReader s = sceneWithout(disabledSlot, modal, removedSlot, openSlots)
                .focusMove(targetSlot, moves).attach(new SceneReader());
        m.update(s.overlays(), beforeSlot == 0 ? 0 : id(beforeSlot));
        return m.settle(s, afterSlot == 0 ? 0 : id(afterSlot));
    }

    /** The host follows the engine: an element that asked first, then the opener of a closed overlay, then, without a usable focus, any other move. */
    private static void followsTheEngine(Check c) {
        final long keep = OverlayFocusRestore.step(OverlayFocusRestore.ACTION_KEEP, 0);
        final int root = 1;
        final int[] none = {};
        final OverlayFocusRestore m = new OverlayFocusRestore();
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 3), restore(C_BTN), "an element asks for the focus");
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 3), keep, "once, not again with the next frame");
        c.eq(moved(m, none, 0, 0, 0, OPENER, 5), restore(OPENER), "nothing had the focus");
        c.eq(moved(m, none, OPENER, OPENER, 0, OPENER, 7), keep, "it has the focus already");
        c.eq(moved(m, none, OPENER, OPENER, 0, 0, 9), keep, "people moved the focus on");
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 9), keep, "that move is over");
        c.eq(moved(m, none, OPENER, OPENER, OPENER, root, 12), restore(root), "the next one after a removed element");
        c.eq(moved(m, none, OPENER, OPENER, OPENER, 0, 14),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_BLUR, 0), "no next one");
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 16), keep, "a usable focus stays: the engine does not know every one");
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 19), restore(C_BTN), "unless an element asks");
        c.eq(moved(m, none, OPENER, OPENER, 0, OPENER, root, 22), restore(root), "the next one after a disabled element");
        c.eq(moved(m, none, OPENER, OPENER, 0, OPENER, 0, 24), keep, "without a next one, its own control knows what to do");
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, C_BTN, 27), keep, "one that is disabled gets none, even if it asks");
        // A menu closes: its opener gets the focus back, unless an element asked for it in the same frame.
        final int[] menu = {POP};
        m.clear();
        c.eq(moved(m, menu, OPENER, POP_BTN, 0, 0, 0), keep, "menu opened");
        c.eq(moved(m, none, POP_BTN, POP_BTN, 0, C_BTN, 2), restore(OPENER), "the opener wins over a recovery");
        c.eq(moved(m, menu, OPENER, POP_BTN, 0, C_BTN, 2), keep, "menu opened again");
        c.eq(moved(m, none, POP_BTN, POP_BTN, 0, C_BTN, 5), restore(C_BTN), "an element that asks wins over the opener");
        c.eq(moved(m, menu, OPENER, POP_BTN, 0, 0, 5), keep, "menu opened a third time");
        c.eq(moved(m, none, POP_BTN, POP_BTN, 0, OPENER, C_BTN, 8), restore(C_BTN), "the opener is disabled: the next one");
        c.eq(moved(m, menu, OPENER, POP_BTN, 0, 0, 8), keep, "menu opened a fourth time");
        c.eq(moved(m, none, POP_BTN, POP_BTN, 0, OPENER, 0, 8),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_BLUR, 0), "nothing keeps the focus without a next one");
        // A modal opens: the engine names its first element. Elements outside of it get nothing.
        final int[] openA = {MODAL_A};
        m.clear();
        c.eq(moved(m, openA, OPENER, OPENER, 0, A_BTN, 2), restore(A_BTN), "into the opened modal");
        c.eq(m.opener(), id(OPENER), "its opener is remembered");
        c.eq(moved(m, openA, A_BTN, A_BTN, 0, OPENER, 5), keep, "not out of the modal");
        m.clear();
        c.eq(moved(m, openA, OPENER, OPENER, 0, 0, 2),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_TRAP, 0), "the modal takes the focus without a move");
        c.eq(moved(m, openA, 0, 0, 0, 0, 2), keep, "once: an unfocused window is left alone then");
        c.eq(moved(m, openA, 0, OPENER, 0, 0, 2),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_TRAP, 0), "a focus outside of the modal is not");
        m.clear();
        c.eq(moved(m, none, OPENER, OPENER, 0, C_BTN, 3), restore(C_BTN), "a new surface counts again");
        // Programmatic blur (`FOCUS_MOVES_BLUR`) clears focus only when the host still focuses the requested node.
        final int blurBit = NvRuntimeAbi.FOCUS_MOVES_BLUR;
        c.eq(moved(m, none, OPENER, OPENER, 0, OPENER, 5 | blurBit),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_BLUR, 0), "blur request clears matching focus");
        c.eq(moved(m, none, OPENER, OPENER, 0, OPENER, 5 | blurBit), keep, "blur request fires once");
        c.eq(moved(m, none, OPENER, C_BTN, 0, OPENER, 7 | blurBit), keep, "blur request ignores moved focus");
        c.eq(moved(m, none, 0, 0, 0, OPENER, 9 | blurBit), keep, "blur request is no-op when unfocused");
        nestedFramesKeepTheirMove(c);
        nestedFramesTakeBackWhatIsOver(c);
        aBusyRuntimeTakesNoFocusAway(c);
        aTrapThatWaitedLooksAgain(c);
        aRefusedFocusNeverStaysInAClosedPopover(c);
        aRefusedFocusGoesToNobody(c);
    }

    /** Two frames that a focus callback causes: the second one has nothing to say and does not take back the first one's move. */
    private static void nestedFramesKeepTheirMove(Check c) {
        final OverlayFocusRestore m = new OverlayFocusRestore();
        final int[] focused = {id(OPENER)};
        final int[] calls = {0};
        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                focused[0] = nodeId;
                if (calls[0]++ == 0) {
                    m.settleHost(sceneBuilder(0, 0).focusMove(C_BTN, 5).attach(new SceneReader()), focused[0], this);
                    m.settleHost(sceneBuilder(0, 0).focusMove(C_BTN, 5).attach(new SceneReader()), focused[0], this);
                }
                return true;
            }
            @Override public void clearFocus() { focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) { return NvRuntimeAbi.STATUS_OK; }
        };
        m.settleHost(sceneBuilder(0, 0).focusMove(B_BTN, 3).attach(new SceneReader()), id(OPENER), host);
        c.eq(focused[0], id(C_BTN), "the last move wins");
    }

    /** A host that has the focus in {@code focused[0]}, and in which the first focus that it gives causes {@code frames}. */
    private static OverlayFocusRestore.FocusHost hostWith(
            OverlayFocusRestore m, int[] focused, int refused, SceneReader... frames) {
        final boolean[] isFirst = {true};
        return new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                final boolean takes = nodeId != refused;
                if (takes) focused[0] = nodeId;
                if (isFirst[0]) {
                    isFirst[0] = false;
                    for (SceneReader frame : frames) m.settleHost(frame, focused[0], this);
                }
                return takes;
            }
            @Override public void clearFocus() { focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                outTarget[0] = id(A_BTN);
                return NvRuntimeAbi.STATUS_OK;
            }
        };
    }

    private static SceneReader frame(int disabledSlot, int removedSlot, int targetSlot, int moves, int... openSlots) {
        int modal = 0;
        for (int slot : openSlots) if (slot != POP) modal = slot;
        return sceneWithout(disabledSlot, modal, removedSlot, openSlots).focusMove(targetSlot, moves).attach(new SceneReader());
    }

    /** What the first of two nested frames wanted is over once the second one takes away what it was about. */
    private static void nestedFramesTakeBackWhatIsOver(Check c) {
        final int[] focused = {id(OPENER)};
        // The element is gone, disabled, or outside of a modal by then.
        final SceneReader[] then = {frame(0, C_BTN, 0, 6), frame(C_BTN, 0, 0, 6), frame(0, 0, 0, 6, MODAL_A)};
        for (SceneReader last : then) {
            final OverlayFocusRestore m = new OverlayFocusRestore();
            focused[0] = id(OPENER);
            m.settleHost(frame(0, 0, A_BTN, 3), id(OPENER), hostWith(m, focused, 0, frame(0, 0, C_BTN, 5), last));
            c.eq(focused[0], id(A_BTN), "the move of the frame in between is over");
        }
        // The modal closes before it takes the focus.
        OverlayFocusRestore m = new OverlayFocusRestore();
        focused[0] = id(OPENER);
        m.settleHost(frame(0, 0, C_BTN, 3), id(OPENER), hostWith(m, focused, 0, frame(0, 0, 0, 4, MODAL_A), frame(0, 0, 0, 4)));
        c.eq(focused[0], id(C_BTN), "the modal is closed: it takes no focus");
        // What had the focus is there again, so nothing takes it away.
        m = new OverlayFocusRestore();
        focused[0] = id(OPENER);
        m.settleHost(frame(0, 0, C_BTN, 3), id(OPENER), hostWith(m, focused, 0, frame(0, C_BTN, 0, 4), frame(0, 0, 0, 4)));
        c.eq(focused[0], id(C_BTN), "it is there again");
        // An element refuses the focus, and a frame in between has another one for it: nothing of the first frame counts.
        m = new OverlayFocusRestore();
        focused[0] = id(A_BTN);
        m.settleHost(frame(0, 0, B_BTN, 3, MODAL_A), id(A_BTN),
                hostWith(m, focused, id(B_BTN), frame(0, 0, C_BTN, 5)));
        c.eq(focused[0], id(C_BTN), "the later frame decides");
    }

    /** A trap that has to wait takes no focus away that it cannot look at. */
    private static void aBusyRuntimeTakesNoFocusAway(Check c) {
        final OverlayFocusRestore m = new OverlayFocusRestore();
        final int[] focused = {id(OPENER)};
        final int[] cleared = {0};
        final int[] calls = {0};
        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                focused[0] = nodeId;
                if (calls[0]++ == 0) {
                    m.settleHost(frame(0, 0, 0, 4, MODAL_A), focused[0], this);
                    focused[0] = id(A_BTN);  // People are faster than the trap.
                }
                return true;
            }
            @Override public void clearFocus() { cleared[0]++; focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) { return NvRuntimeAbi.STATUS_BUSY; }
        };
        m.settleHost(frame(0, 0, C_BTN, 3), id(OPENER), host);
        c.eq(focused[0], id(A_BTN), "the element in the modal keeps the focus");
        c.eq(cleared[0], 0, "nobody lost it in between");
    }

    /** Between a trap and the end of the frame, the modal can close, and an element in it can get the focus. */
    private static void aTrapThatWaitedLooksAgain(Check c) {
        final int[] focused = {0};
        final int[] cleared = {0};
        final int[] asked = {0};
        final int[] status = {NvRuntimeAbi.STATUS_BUSY};
        final Runnable[] onClear = {null};
        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) { focused[0] = nodeId; return true; }
            @Override public void clearFocus() {
                cleared[0]++;
                focused[0] = 0;
                if (onClear[0] != null) onClear[0].run();
            }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                asked[0]++;
                outTarget[0] = 0;
                return status[0];
            }
        };
        // Neither a runtime that names no element nor one that cannot say takes the focus from an element in the modal.
        for (int then : new int[] {NvRuntimeAbi.STATUS_OK, NvRuntimeAbi.STATUS_UNSUPPORTED}) {
            final OverlayFocusRestore m = new OverlayFocusRestore();
            status[0] = NvRuntimeAbi.STATUS_BUSY;
            focused[0] = id(OPENER);
            m.settleHost(frame(0, 0, 0, 2, MODAL_A), id(OPENER), host);
            c.eq(focused[0], 0, "the element behind the modal lost the focus");
            focused[0] = id(A_BTN);
            cleared[0] = 0;
            status[0] = then;
            m.completePendingTrap(host);
            c.eq(focused[0], id(A_BTN), "the element in the modal keeps the focus");
            c.eq(cleared[0], 0, "nobody lost it in between");
        }
        // The app answers the lost focus with a frame that closes the modal: there is nothing left to trap in.
        final OverlayFocusRestore closing = new OverlayFocusRestore();
        status[0] = NvRuntimeAbi.STATUS_BUSY;
        focused[0] = id(C_BTN);
        onClear[0] = () -> {
            onClear[0] = null;
            closing.settleHost(frame(0, OPENER, 0, 2), 0, host);
        };
        closing.settleHost(frame(0, OPENER, 0, 2, MODAL_A), id(C_BTN), host);
        asked[0] = 0;
        closing.completePendingTrap(host);
        c.eq(asked[0], 0, "the modal is closed: nobody looks for an element in it");
    }

    /** A frame inside of a frame closes the popover with the focus, and its opener in the modal refuses that. */
    private static void aRefusedFocusNeverStaysInAClosedPopover(Check c) {
        final OverlayFocusRestore m = new OverlayFocusRestore();
        final int[] focused = {id(A_BTN)};
        final boolean[] isOpen = {false};
        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                if (nodeId == id(A_BTN)) return false;
                focused[0] = nodeId;
                if (isOpen[0]) {
                    isOpen[0] = false;
                    focused[0] = id(POP_BTN);
                    m.settleHost(frame(0, 0, 0, 4, MODAL_A), focused[0], this);
                }
                return true;
            }
            @Override public void clearFocus() { focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                outTarget[0] = id(MODAL_A);
                return NvRuntimeAbi.STATUS_OK;
            }
        };
        m.settleHost(frame(0, 0, 0, 0, MODAL_A), id(A_BTN), host);
        m.settleHost(frame(0, 0, 0, 0, MODAL_A, POP), id(A_BTN), host);
        c.eq(m.opener(), id(A_BTN), "the popover has an opener");
        isOpen[0] = true;
        m.settleHost(frame(0, 0, MODAL_A, 3, MODAL_A, POP), id(A_BTN), host);
        c.eq(focused[0], 0, "and nobody gets it who was not asked");
    }

    /** On a touch screen, neither a button nor a dialog takes the native focus. The field next to it does not get it instead. */
    private static void aRefusedFocusGoesToNobody(Check c) {
        for (int before : new int[] {0, OPENER, A_BTN}) {
            final OverlayFocusRestore m = new OverlayFocusRestore();
            final int[] focused = {before == 0 ? 0 : id(before)};
            final int[] asked = {0};
            final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
                @Override public int focusedNode() { return focused[0]; }
                @Override public boolean focusNode(int nodeId) { return false; }
                @Override public void clearFocus() { focused[0] = 0; }
                @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                    asked[0]++;
                    return NvRuntimeAbi.STATUS_OK;
                }
            };
            m.settleHost(frame(0, 0, B_BTN, 3, MODAL_A, MODAL_B), focused[0], host);
            c.eq(focused[0], 0, "nobody has the focus");
            c.eq(asked[0], 0, "nobody looks for another element");
            m.settleHost(frame(0, 0, B_BTN, 3, MODAL_A, MODAL_B), 0, host);
            c.eq(asked[0], 0, "also not in the next frame");
        }
    }

    private static long restore(int slot) {
        return OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(slot));
    }

    private static long sync(
            OverlayFocusRestore m, int topmostModalSlot, int[] openSlots, int beforeSlot, int afterSlot, int removedSlot) {
        final SceneReader s = buildScene(topmostModalSlot, removedSlot, openSlots);
        m.update(s.overlays(), beforeSlot == 0 ? 0 : id(beforeSlot));
        return m.settle(s, afterSlot == 0 ? 0 : id(afterSlot));
    }

    static void run(Check c) {
        followsTheEngine(c);
        final long keep = OverlayFocusRestore.step(OverlayFocusRestore.ACTION_KEEP, 0);
        final long trap = OverlayFocusRestore.step(OverlayFocusRestore.ACTION_TRAP, 0);
        final long blur = OverlayFocusRestore.step(OverlayFocusRestore.ACTION_BLUR, 0);

        final int[] none = {};
        final int[] openA = {MODAL_A};
        final int[] aPop = {MODAL_A, POP};
        final int[] nested = {MODAL_A, MODAL_B};
        final int[] openC = {MODAL_C};

        final OverlayFocusRestore m = new OverlayFocusRestore();
        c.eq(sync(m, 0, none, OPENER, OPENER, 0), keep, "no modal keeps focus");
        c.eq(sync(m, MODAL_A, openA, OPENER, OPENER, 0), trap, "modal opens -> trap");
        c.eq(m.opener(), id(OPENER), "opener remembered");
        c.eq(sync(m, MODAL_A, openA, A_BTN, A_BTN, 0), keep, "focus inside modal kept");
        // Popover inside modal: active layer; closing restores opener inside modal.
        c.eq(sync(m, MODAL_A, aPop, A_BTN, POP_BTN, 0), keep, "popover inside modal keeps focus");
        c.eq(m.opener(), id(A_BTN), "popover opener is A_BTN");
        c.eq(sync(m, MODAL_A, openA, POP_BTN, POP_BTN, 0),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(A_BTN)),
                "closing popover inside modal restores A_BTN");
        // Nested modal: traps, closing restores opener in outer modal.
        c.eq(sync(m, MODAL_B, nested, A_BTN, A_BTN, 0), trap, "nested modal traps");
        c.eq(m.opener(), id(A_BTN), "nested modal opener is A_BTN");
        c.eq(sync(m, MODAL_B, nested, B_BTN, B_BTN, 0), keep, "focus in nested modal kept");
        c.eq(sync(m, MODAL_A, openA, B_BTN, B_BTN, 0),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(A_BTN)),
                "closing nested modal restores A_BTN");
        // Outer modal closes: restores original opener even if host already dropped focus.
        c.eq(sync(m, 0, none, A_BTN, 0, 0),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(OPENER)),
                "closing outer modal restores OPENER");
        c.eq(m.opener(), 0, "opener stack empty");
        // Removed opener: focus left in hidden modal is blurred.
        c.eq(sync(m, MODAL_A, openA, OPENER, A_BTN, 0), keep, "modal opened");
        c.eq(sync(m, 0, none, A_BTN, A_BTN, OPENER), blur, "removed opener blurs");
        // Removed opener with outer modal still open: traps into outer modal.
        m.clear();
        c.eq(sync(m, MODAL_A, openA, OPENER, A_BTN, 0), keep, "outer opened");
        c.eq(sync(m, MODAL_B, nested, A_BTN, B_BTN, 0), keep, "inner opened");
        c.eq(sync(m, MODAL_A, openA, B_BTN, B_BTN, A_BTN), trap, "removed inner opener traps in outer modal");
        // Modal replacing closed modal inherits opener.
        m.clear();
        c.eq(sync(m, MODAL_A, openA, OPENER, A_BTN, 0), keep, "A opened");
        c.eq(sync(m, MODAL_C, openC, A_BTN, A_BTN, 0), trap, "C replaces A -> trap");
        c.eq(m.opener(), id(OPENER), "C inherits OPENER");
        c.eq(sync(m, 0, none, C_BTN, C_BTN, 0),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(OPENER)),
                "closing C restores OPENER");
        // Both nested modals closed at once: outer opener wins.
        c.eq(sync(m, MODAL_A, openA, OPENER, A_BTN, 0), keep, "A opened again");
        c.eq(sync(m, MODAL_B, nested, A_BTN, B_BTN, 0), keep, "B opened again");
        c.eq(sync(m, 0, none, B_BTN, B_BTN, 0),
                OverlayFocusRestore.step(OverlayFocusRestore.ACTION_RESTORE, id(OPENER)),
                "closing both nested modals restores OPENER");
        // Re-entrant updates before one settle: first focusedBefore wins.
        final SceneReader sA = buildScene(MODAL_A, 0, openA);
        m.update(sA.overlays(), id(OPENER));
        m.update(sA.overlays(), id(A_BTN));
        c.eq(m.opener(), id(OPENER), "re-entrant update keeps first focusedBefore");
        c.eq(m.settle(sA, id(A_BTN)), keep, "re-entrant settle keeps A_BTN");
        // One that closes and opens again before the settle is still the same: its opener is not an element inside of it.
        for (boolean byId : new boolean[] {false, true}) {
            m.clear();
            m.update(sA.overlays(), id(OPENER));
            c.eq(m.settle(sA, id(A_BTN)), keep, "A opened, A_BTN has the focus");
            if (byId) {
                m.updateIds(new int[0], 0, id(A_BTN));
                m.updateIds(new int[] {id(MODAL_A)}, 1, id(A_BTN));
            } else {
                m.update(buildScene(0, 0).overlays(), id(A_BTN));
                m.update(sA.overlays(), id(A_BTN));
            }
            c.eq(m.opener(), id(OPENER), "A closed and opened again keeps its opener");
            c.eq(m.settle(sA, id(A_BTN)), keep, "and the focus stays in it");
            c.eq(sync(m, 0, none, A_BTN, A_BTN, 0), restore(OPENER), "until A closes");
        }

        testBusyTrapAndReentrantSettle(c);
        testRefusedRestoreClears(c);
    }

    /** STATUS_BUSY -> completePendingTrap -> re-entrant frame opening/closing another overlay. */
    private static void testBusyTrapAndReentrantSettle(Check c) {
        final int[] openA = {MODAL_A};
        final int[] nested = {MODAL_A, MODAL_B};
        final int[] none = {};
        final OverlayFocusRestore m = new OverlayFocusRestore();
        final int[] focused = {id(OPENER)};
        final boolean[] inFrame = {true};
        final int[] traverseTarget = {id(A_BTN)};
        final boolean[] triggerModalBOnABtnFocus = {true};

        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                focused[0] = nodeId;
                // Simulate a synchronous re-entrant frame arriving while completePendingTrap holds settlingFocus:
                // focusing A_BTN opens nested Modal B!
                if (nodeId == id(A_BTN) && triggerModalBOnABtnFocus[0]) {
                    triggerModalBOnABtnFocus[0] = false;
                    traverseTarget[0] = id(B_BTN);
                    final SceneReader sB = buildScene(MODAL_B, 0, nested);
                    m.settleHost(sB, id(A_BTN), this);
                }
                return true;
            }
            @Override public void clearFocus() { focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                if (inFrame[0]) return NvRuntimeAbi.STATUS_BUSY;
                outTarget[0] = traverseTarget[0];
                outFlags[0] = 0;
                return NvRuntimeAbi.STATUS_OK;
            }
        };

        // 1. Modal A opens during inFrame -> focusTraverseFirst returns STATUS_BUSY, blurs opener, arms pending trap.
        final SceneReader sA = buildScene(MODAL_A, 0, openA);
        m.settleHost(sA, id(OPENER), host);
        c.eq(focused[0], 0, "STATUS_BUSY clears inactive opener until afterFrame");
        c.eq(m.opener(), id(OPENER), "Modal A opener recorded");

        // 2. afterFrame: completePendingTrap focuses A_BTN -> re-entrantly opens Modal B -> settles trap into B_BTN!
        inFrame[0] = false;
        m.completePendingTrap(host);
        c.eq(focused[0], id(B_BTN), "completePendingTrap loop-settles re-entrant Modal B trap into B_BTN");
        c.eq(m.opener(), id(A_BTN), "re-entrant settleHost updated opener stack for Modal B");

        // 3. Closing Modal B restores A_BTN; closing Modal A restores OPENER.
        m.settleHost(buildScene(MODAL_A, 0, openA), id(B_BTN), host);
        c.eq(focused[0], id(A_BTN), "closing re-entrantly opened Modal B restores A_BTN");
        m.settleHost(buildScene(0, 0, none), id(A_BTN), host);
        c.eq(focused[0], id(OPENER), "closing Modal A restores original OPENER");
    }

    /** An opener that refuses the focus leaves it to nobody, with and without a modal around it. */
    private static void testRefusedRestoreClears(Check c) {
        final int[] openA = {MODAL_A};
        final int[] nested = {MODAL_A, MODAL_B};
        final int[] none = {};
        final OverlayFocusRestore m = new OverlayFocusRestore();
        final int[] focused = {id(OPENER)};
        final int[] refusedNode = {0};
        final int[] traverseTarget = {id(A_BTN)};

        final OverlayFocusRestore.FocusHost host = new OverlayFocusRestore.FocusHost() {
            @Override public int focusedNode() { return focused[0]; }
            @Override public boolean focusNode(int nodeId) {
                if (nodeId == refusedNode[0]) return false;
                focused[0] = nodeId;
                return true;
            }
            @Override public void clearFocus() { focused[0] = 0; }
            @Override public int focusTraverseFirst(int[] outTarget, int[] outFlags) {
                outTarget[0] = traverseTarget[0];
                outFlags[0] = 0;
                return NvRuntimeAbi.STATUS_OK;
            }
        };

        // Case 1: Nested modal B closes, live opener A_BTN refuses focus -> no other element of Modal A gets it.
        m.settleHost(buildScene(MODAL_A, 0, openA), id(OPENER), host);
        c.eq(focused[0], id(A_BTN), "Modal A trapped into A_BTN");
        traverseTarget[0] = id(B_BTN);
        m.settleHost(buildScene(MODAL_B, 0, nested), id(A_BTN), host);
        c.eq(focused[0], id(B_BTN), "Modal B trapped into B_BTN");
        refusedNode[0] = id(A_BTN);
        traverseTarget[0] = id(POP_BTN);  // next focusable inside Modal A
        m.settleHost(buildScene(MODAL_A, 0, openA), id(B_BTN), host);
        c.eq(focused[0], 0, "refused restore inside open Modal A clears focus to 0");

        // Case 2: Outer modal A closes, live OPENER refuses focus -> clears focus to 0 (never stays in closed modal).
        refusedNode[0] = id(OPENER);
        m.settleHost(buildScene(0, 0, none), id(POP_BTN), host);
        c.eq(focused[0], 0, "refused restore with no modal open clears focus to 0");
    }
}
