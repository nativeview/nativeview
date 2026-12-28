//! Governance, focused-control activation-key protection, IME composition guards, live
//! held-modifier tracking, introspection (`group`/`label`/`alternatives`), `capture`/`within`
//! scoping, and zero-allocation multi-key chords (`g` then `p`) in `nativeview-shortcuts`.

use std::hint::black_box;

use nativeview_abi::NodeId;
use nativeview_shortcuts::{
    ActiveShortcuts, HeldModifiersState, ModFlags, NamedShortcutKey, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutInput, ShortcutRegistration, ShortcutRegistry, ShortcutResolution,
    ShortcutSpec,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn focused_control_keeps_enter_and_space_unless_explicitly_opted_in() {
    let mut reg = ShortcutRegistry::new();
    let root = reg.push_scope(0, true, false);

    // Exact minimal regression case: page-wide `use_shortcut(Enter, open_details)` beside a
    // focused `Button` (plus Space, Cmd+Enter, and an explicitly opted-in Space shortcut).
    let open_details = reg.register(root, ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter));
    let toggle_play = reg.register(root, ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Space));
    let submit_cmd_enter = reg.register(
        root,
        ShortcutSpec::named(ModFlags::PRIMARY, NamedShortcutKey::Enter),
    );

    let enter_on_button = ShortcutInput {
        key: "Enter",
        code: "Enter",
        in_interactive_control: true,
        ..ShortcutInput::default()
    };
    let space_on_button = ShortcutInput {
        key: " ",
        code: "Space",
        in_interactive_control: true,
        ..ShortcutInput::default()
    };
    let enter_unfocused = ShortcutInput {
        key: "Enter",
        code: "Enter",
        in_interactive_control: false,
        ..ShortcutInput::default()
    };
    let cmd_enter_on_button = ShortcutInput {
        key: "Enter",
        code: "Enter",
        meta: true,
        in_interactive_control: true,
        ..ShortcutInput::default()
    };

    // Focused button keeps its own Enter and Space activation keys!
    assert_eq!(
        reg.resolve(&enter_on_button, PlatformKeyStyle::Apple),
        None,
        "page-wide Enter shortcut must not steal activation from a focused Button"
    );
    assert_eq!(
        reg.resolve(&space_on_button, PlatformKeyStyle::Apple),
        None,
        "page-wide Space shortcut must not steal activation from a focused Button"
    );

    // ActiveShortcuts (Web/runtime preventDefault check) must also NOT call preventDefault!
    let mut packed = Vec::new();
    reg.collect_active_packed(&mut packed);
    assert!(!ActiveShortcuts::slice_matches_prevent_default(
        &packed,
        &enter_on_button,
        PlatformKeyStyle::Apple,
    ));
    assert!(!ActiveShortcuts::slice_matches_prevent_default(
        &packed,
        &space_on_button,
        PlatformKeyStyle::Apple,
    ));

    // Modified Cmd+Enter still fires while Button holds focus, and unfocused Enter still fires.
    assert_eq!(
        reg.resolve(&cmd_enter_on_button, PlatformKeyStyle::Apple),
        Some(submit_cmd_enter)
    );
    assert_eq!(
        reg.resolve(&enter_unfocused, PlatformKeyStyle::Apple),
        Some(open_details)
    );
    assert_eq!(
        reg.resolve(
            &ShortcutInput { key: " ", code: "Space", ..ShortcutInput::default() },
            PlatformKeyStyle::Apple
        ),
        Some(toggle_play)
    );

    // Explicit opt-in `.allow_on_interactive_control()` overrides the guard.
    let force_enter = reg.register(
        root,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter)
            .allow_on_interactive_control(),
    );
    assert_eq!(
        reg.resolve(&enter_on_button, PlatformKeyStyle::Apple),
        Some(force_enter)
    );
    reg.collect_active_packed(&mut packed);
    assert!(ActiveShortcuts::slice_matches_prevent_default(
        &packed,
        &enter_on_button,
        PlatformKeyStyle::Apple,
    ));
}

#[test]
fn ime_composition_enter_never_triggers_shortcuts_or_chords() {
    let mut reg = ShortcutRegistry::new();
    let root = reg.push_scope(0, true, false);
    let _enter = reg.register(root, ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter));

    for ime_input in [
        ShortcutInput { key: "Enter", code: "Enter", is_composing: true, ..Default::default() },
        ShortcutInput { key: "Enter", code: "Enter", key_code: 229, ..Default::default() },
        ShortcutInput { key: "Process", code: "Enter", ..Default::default() },
        ShortcutInput { key: "Dead", code: "Enter", ..Default::default() },
    ] {
        assert_eq!(reg.resolve(&ime_input, PlatformKeyStyle::Apple), None);
        assert_eq!(
            reg.resolve_ex(&ime_input, PlatformKeyStyle::Apple, 100, |_| true),
            ShortcutResolution::None
        );
    }
}

#[test]
fn held_modifiers_track_platform_primary_and_clear_on_blur() {
    let mut apple = HeldModifiersState::new();
    assert_eq!(apple.flags(), ModFlags::EMPTY);

    // Pressing Meta on Apple sets META | PRIMARY.
    assert!(apple.on_key_down("Meta", false, false, false, false, PlatformKeyStyle::Apple));
    assert!(apple.contains(ModFlags::META | ModFlags::PRIMARY));
    assert!(!apple.contains(ModFlags::ALT));

    // Pressing Alt adds ALT.
    assert!(apple.on_key_down("Alt", true, false, false, true, PlatformKeyStyle::Apple));
    assert!(apple.contains(ModFlags::PRIMARY | ModFlags::ALT));

    // Releasing Alt clears ALT even if host still sets alt=true on the KeyUp event.
    assert!(apple.on_key_up("Alt", true, false, false, true, PlatformKeyStyle::Apple));
    assert!(apple.contains(ModFlags::PRIMARY));
    assert!(!apple.contains(ModFlags::ALT));

    // Window blur clears all held modifiers so hints never stick.
    assert!(apple.on_blur());
    assert_eq!(apple.flags(), ModFlags::EMPTY);
    assert!(!apple.on_blur(), "second blur when already empty reports no change");

    // On Standard platforms, Control maps to PRIMARY.
    let mut std_held = HeldModifiersState::new();
    assert!(std_held.on_key_down("Control", false, true, false, false, PlatformKeyStyle::Standard));
    assert!(std_held.contains(ModFlags::CTRL | ModFlags::PRIMARY));
}

#[test]
fn introspection_capture_within_alternatives_and_zero_alloc_chords() {
    let (_, probe) = count_allocs(|| black_box(vec![0u8; 64]).len());
    assert!(probe >= 1, "CountingAlloc must observe allocations");

    let mut reg = ShortcutRegistry::new();
    let root = reg.push_scope(0, true, false);
    let panel_a = NodeId::from_raw(10).unwrap();
    let panel_b = NodeId::from_raw(20).unwrap();

    // Multi-key chord: `g` then `p` with timeout 500ms, metadata, and alternative `Cmd+Shift+P`.
    let go_projects_seq = ShortcutSpec::logical_char(ModFlags::EMPTY, 'g')
        .then(ShortcutSpec::logical_char(ModFlags::EMPTY, 'p'))
        .timeout_ms(500);
    let go_projects = reg.register_with(
        root,
        ShortcutRegistration::new(go_projects_seq)
            .alternative(ShortcutSpec::physical(
                ModFlags::PRIMARY | ModFlags::SHIFT,
                PhysicalKeyCode::KeyP,
            ))
            .group("Navigation")
            .label("Go to Projects"),
    );

    // Subtree-scoped (`within`) binding on `panel_a`.
    let panel_save = reg.register_with(
        root,
        ShortcutRegistration::new(ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyS))
            .group("Editor")
            .label("Save Panel A")
            .within(Some(panel_a)),
    );

    // Capture-phase binding beating regular binding on the same key.
    let regular_f = reg.register(root, ShortcutSpec::logical_char(ModFlags::EMPTY, 'f'));
    let capture_f = reg.register_with(
        root,
        ShortcutRegistration::new(ShortcutSpec::logical_char(ModFlags::EMPTY, 'f'))
            .group("Search")
            .label("Capture Find")
            .capture(true),
    );
    let _ = regular_f;

    // Introspection returns all active shortcuts with group/label/alternatives/within/capture.
    let active = reg.active_shortcuts();
    let proj_info = active.iter().find(|s| s.id == go_projects).expect("go_projects info");
    assert_eq!(proj_info.group, "Navigation");
    assert_eq!(proj_info.label, "Go to Projects");
    assert!(proj_info.primary.is_chord());
    assert_eq!(proj_info.alternatives.len(), 1);
    let mut formatted = String::new();
    proj_info.primary.format_into(PlatformKeyStyle::Apple, &mut formatted);
    assert_eq!(formatted, "G then P");

    // Capture wins over regular on `'f'`.
    let f_in = ShortcutInput { key: "f", code: "KeyF", ..Default::default() };
    assert_eq!(
        reg.resolve_ex(&f_in, PlatformKeyStyle::Apple, 100, |_| true),
        ShortcutResolution::Matched { id: capture_f, prevent_default: true }
    );

    // `within` guard allows `panel_a` and rejects `panel_b`.
    let cmd_s = ShortcutInput { key: "s", code: "KeyS", meta: true, ..Default::default() };
    assert_eq!(
        reg.resolve_ex(&cmd_s, PlatformKeyStyle::Apple, 100, |n| n == panel_b),
        ShortcutResolution::None
    );
    assert_eq!(
        reg.resolve_ex(&cmd_s, PlatformKeyStyle::Apple, 100, |n| n == panel_a),
        ShortcutResolution::Matched { id: panel_save, prevent_default: true }
    );

    // Alternative binding (`Cmd+Shift+P`) matches immediately.
    let alt_cmd = ShortcutInput {
        key: "p",
        code: "KeyP",
        meta: true,
        shift: true,
        ..Default::default()
    };
    assert_eq!(
        reg.resolve_ex(&alt_cmd, PlatformKeyStyle::Apple, 100, |_| true),
        ShortcutResolution::Matched { id: go_projects, prevent_default: true }
    );

    // Chord `g` then `p` within timeout -> PendingChord then Matched(go_projects).
    let g_in = ShortcutInput { key: "g", code: "KeyG", ..Default::default() };
    let p_in = ShortcutInput { key: "p", code: "KeyP", ..Default::default() };
    let esc_in = ShortcutInput { key: "Escape", code: "Escape", ..Default::default() };

    assert_eq!(
        reg.resolve_ex(&g_in, PlatformKeyStyle::Apple, 1_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert!(reg.has_pending_chord());
    assert_eq!(
        reg.resolve_ex(&p_in, PlatformKeyStyle::Apple, 1_200, |_| true),
        ShortcutResolution::Matched { id: go_projects, prevent_default: true }
    );
    assert!(!reg.has_pending_chord());

    // Timeout resets pending chord cleanly (1_000 + 500 < 1_600).
    assert_eq!(
        reg.resolve_ex(&g_in, PlatformKeyStyle::Apple, 2_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&p_in, PlatformKeyStyle::Apple, 2_600, |_| true),
        ShortcutResolution::None
    );
    assert!(!reg.has_pending_chord());

    // Escape cancels pending chord cleanly and consumes Escape so enclosing dialogs stay open.
    assert_eq!(
        reg.resolve_ex(&g_in, PlatformKeyStyle::Apple, 3_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&esc_in, PlatformKeyStyle::Apple, 3_050, |_| true),
        ShortcutResolution::CancelledChord
    );
    assert!(!reg.has_pending_chord());
    // Escape with NO pending chord returns None so CloseWatcher / dialogs still receive it.
    assert_eq!(
        reg.resolve_ex(&esc_in, PlatformKeyStyle::Apple, 3_100, |_| true),
        ShortcutResolution::None
    );

    // Mismatch (`g` then `f`) clears chord and falls through to single-key `capture_f`.
    assert_eq!(
        reg.resolve_ex(&g_in, PlatformKeyStyle::Apple, 4_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&f_in, PlatformKeyStyle::Apple, 4_050, |_| true),
        ShortcutResolution::Matched { id: capture_f, prevent_default: true }
    );

    // Steady-state chord dispatch performs ZERO heap allocations!
    let (res, allocs) = count_allocs(|| {
        let mut last = ShortcutResolution::None;
        for i in 0..32u64 {
            let t = 10_000 + i * 1_000;
            let _ = black_box(reg.resolve_ex(black_box(&g_in), PlatformKeyStyle::Apple, t, |_| true));
            last = black_box(reg.resolve_ex(black_box(&p_in), PlatformKeyStyle::Apple, t + 50, |_| true));
        }
        last
    });
    assert_eq!(res, ShortcutResolution::Matched { id: go_projects, prevent_default: true });
    assert_eq!(allocs, 0, "steady-state chord resolution must allocate 0 bytes");
}

#[test]
fn chord_modifiers_repeats_deadlines_panel_isolation_and_unified_prevent_default() {
    let mut reg = ShortcutRegistry::new();
    let scope = reg.push_scope(0, true, false);
    let panel_a = NodeId::new(10, 0);
    let panel_b = NodeId::new(20, 0);

    // 1. Chord `g` then `Shift+P` (500ms timeout) + `g` then `Space` (1200ms timeout).
    let go_shift_p = reg.register_with(
        scope,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'g')
                .then(ShortcutSpec::physical(ModFlags::SHIFT, PhysicalKeyCode::KeyP))
                .timeout_ms(500),
        ),
    );
    let go_space = reg.register_with(
        scope,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'g')
                .then(ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Space))
                .timeout_ms(1_200),
        ),
    );
    // 2. Panel-scoped `/` and panel-scoped chords (`panel_a`: `x -> Space`, `panel_b`: `x -> b`).
    let _panel_slash = reg.register_with(
        scope,
        ShortcutRegistration::new(ShortcutSpec::logical_char(ModFlags::EMPTY, '/'))
            .within(Some(panel_a)),
    );
    let _panel_a_chord = reg.register_with(
        scope,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'x')
                .then(ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Space)),
        )
        .within(Some(panel_a)),
    );
    let _panel_b_chord = reg.register_with(
        scope,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'x')
                .then(ShortcutSpec::logical_char(ModFlags::EMPTY, 'b')),
        )
        .within(Some(panel_b)),
    );
    // 3. Per-alternative & final-step exact `prevent_default` parity.
    let mixed_pd = reg.register_with(
        scope,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'm').prevent_default(false),
        )
        .alternative(ShortcutSpec::logical_char(ModFlags::EMPTY, 'n').prevent_default(true)),
    );

    let g = ShortcutInput { key: "g", code: "KeyG", ..Default::default() };
    let g_rep = ShortcutInput { key: "g", code: "KeyG", repeat: true, ..Default::default() };
    let shift_only = ShortcutInput { key: "Shift", code: "ShiftLeft", shift: true, ..Default::default() };
    let shift_p = ShortcutInput { key: "P", code: "KeyP", shift: true, ..Default::default() };
    let space = ShortcutInput { key: " ", code: "Space", ..Default::default() };
    let slash = ShortcutInput { key: "/", code: "Slash", ..Default::default() };
    let esc = ShortcutInput { key: "Escape", code: "Escape", ..Default::default() };
    let m_in = ShortcutInput { key: "m", code: "KeyM", ..Default::default() };
    let n_in = ShortcutInput { key: "n", code: "KeyN", ..Default::default() };

    assert_eq!(
        reg.resolve_ex(&m_in, PlatformKeyStyle::Apple, 50, |_| true),
        ShortcutResolution::Matched { id: mixed_pd, prevent_default: false }
    );
    assert_eq!(
        reg.resolve_ex(&n_in, PlatformKeyStyle::Apple, 60, |_| true),
        ShortcutResolution::Matched { id: mixed_pd, prevent_default: true }
    );

    // Before chord: global `collect_active_packed` excludes `panel_a`-scoped `/` so browser Find works elsewhere.
    let mut packed = Vec::new();
    reg.collect_active_packed(&mut packed);
    assert!(
        !ActiveShortcuts::slice_matches_prevent_default(&packed, &slash, PlatformKeyStyle::Apple),
        "within-scoped `/` must not call global preventDefault() outside its panel"
    );

    // Standalone modifier (`Shift`) and disallowed repeat (`g` repeat) preserve pending chord `g -> Shift+P`.
    assert_eq!(
        reg.resolve_ex(&g, PlatformKeyStyle::Apple, 1_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    // While chord is pending (unexpired), `collect_active_packed_at` exposes step 2 (`Space`) AND `Escape`.
    reg.collect_active_packed_at(1_050, &mut packed);
    assert!(
        ActiveShortcuts::slice_matches_prevent_default(&packed, &space, PlatformKeyStyle::Apple),
        "pending `g -> Space` must preventDefault on step 2 Space so the page does not scroll"
    );
    assert!(
        ActiveShortcuts::slice_matches_prevent_default(&packed, &esc, PlatformKeyStyle::Apple),
        "pending global chord must preventDefault on Escape cancel"
    );
    // Once expired (`now_ms > deadline_ms`), `collect_active_packed_at` no longer publishes Space or Escape!
    reg.collect_active_packed_at(3_000, &mut packed);
    assert!(!ActiveShortcuts::slice_matches_prevent_default(&packed, &space, PlatformKeyStyle::Apple));
    assert!(!ActiveShortcuts::slice_matches_prevent_default(&packed, &esc, PlatformKeyStyle::Apple));

    assert_eq!(
        reg.resolve_ex(&g_rep, PlatformKeyStyle::Apple, 1_050, |_| true),
        ShortcutResolution::None
    );
    assert!(reg.has_pending_chord(), "disallowed repeat must not cancel pending chord");
    assert_eq!(
        reg.resolve_ex(&shift_only, PlatformKeyStyle::Apple, 1_100, |_| true),
        ShortcutResolution::None
    );
    assert!(reg.has_pending_chord(), "standalone Shift must not cancel pending chord");
    assert_eq!(
        reg.resolve_ex(&shift_p, PlatformKeyStyle::Apple, 1_200, |_| true),
        ShortcutResolution::Matched { id: go_shift_p, prevent_default: true }
    );

    // Per-candidate deadlines: after 700ms, 500ms candidate (`g -> Shift+P`) expired, 1200ms (`g -> Space`) survives!
    assert_eq!(
        reg.resolve_ex(&g, PlatformKeyStyle::Apple, 5_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&space, PlatformKeyStyle::Apple, 5_700, |_| true),
        ShortcutResolution::Matched { id: go_space, prevent_default: true }
    );

    // Scoped pending chord (`panel_a`: `x -> Space`) must NOT leak `Space` or `Escape` into global `collect_active_packed`,
    // and `x` started in `panel_a` must NEVER complete `panel_b`'s `x -> b`.
    let x = ShortcutInput { key: "x", code: "KeyX", ..Default::default() };
    let b = ShortcutInput { key: "b", code: "KeyB", ..Default::default() };
    assert_eq!(
        reg.resolve_ex(&x, PlatformKeyStyle::Apple, 8_000, |n| n == panel_a),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    reg.collect_active_packed_at(8_050, &mut packed);
    assert!(
        !ActiveShortcuts::slice_matches_prevent_default(&packed, &space, PlatformKeyStyle::Apple),
        "scoped pending chord must not leak Space into global preventDefault"
    );
    assert!(
        !ActiveShortcuts::slice_matches_prevent_default(&packed, &esc, PlatformKeyStyle::Apple),
        "scoped pending chord must not leak Escape into global preventDefault"
    );
    assert_eq!(
        reg.resolve_ex(&b, PlatformKeyStyle::Apple, 8_100, |n| n == panel_b),
        ShortcutResolution::None,
        "panel A's pending `x` prefix must not complete panel B's `x -> b` chord"
    );
    assert!(!reg.has_pending_chord());

    // >16 bindings sharing prefix `'z'` (20 chords `z -> a` .. `z -> t`) must NOT truncate candidate 20!
    let mut ids = Vec::new();
    for ch in 'a'..='t' {
        let id = reg.register_with(
            scope,
            ShortcutRegistration::new(
                ShortcutSpec::logical_char(ModFlags::EMPTY, 'z')
                    .then(ShortcutSpec::logical_char(ModFlags::EMPTY, ch)),
            ),
        );
        ids.push((ch, id));
    }
    let z = ShortcutInput { key: "z", code: "KeyZ", ..Default::default() };
    let a = ShortcutInput { key: "a", code: "KeyA", ..Default::default() };
    assert_eq!(
        reg.resolve_ex(&z, PlatformKeyStyle::Apple, 20_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&a, PlatformKeyStyle::Apple, 20_100, |_| true),
        ShortcutResolution::Matched { id: ids[0].1, prevent_default: true },
        "oldest of 20 matching prefix candidates must not be truncated"
    );

    // Highest-priority shared prefix candidate governs `PendingChord::prevent_default` (no OR leak).
    let mut prio_reg = ShortcutRegistry::new();
    let s0 = prio_reg.push_scope(0, true, false);
    let _low = prio_reg.register_with(
        s0,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'q')
                .prevent_default(true)
                .then(ShortcutSpec::logical_char(ModFlags::EMPTY, 'a')),
        ),
    );
    let _high = prio_reg.register_with(
        s0,
        ShortcutRegistration::new(
            ShortcutSpec::logical_char(ModFlags::EMPTY, 'q')
                .prevent_default(false)
                .then(ShortcutSpec::logical_char(ModFlags::EMPTY, 'b')),
        )
        .capture(true),
    );
    let q = ShortcutInput { key: "q", code: "KeyQ", ..Default::default() };
    assert_eq!(
        prio_reg.resolve_ex(&q, PlatformKeyStyle::Apple, 100, |_| true),
        ShortcutResolution::PendingChord { prevent_default: false },
        "highest-priority capture prefix rule's prevent_default must win over lower-priority OR"
    );

    // Escape must NOT be swallowed by a scoped pending chord after focus leaves its `within` subtree.
    assert_eq!(
        reg.resolve_ex(&x, PlatformKeyStyle::Apple, 30_000, |n| n == panel_a),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    assert_eq!(
        reg.resolve_ex(&esc, PlatformKeyStyle::Apple, 30_050, |n| n == panel_b),
        ShortcutResolution::None,
        "Escape outside panel_a must not be consumed by panel_a's ineligible pending chord"
    );
    assert!(!reg.has_pending_chord());

    // Packed `ShortcutBindings::with_pending_deadlines` preserves independent per-continuation
    // deadlines (500 ms `g -> Shift+P` vs 1,200 ms `g -> Space`) in ActiveShortcuts!
    let mut deadline_rules = Vec::new();
    let mut pending_dls = Vec::new();
    assert_eq!(
        reg.resolve_ex(&g, PlatformKeyStyle::Apple, 40_000, |_| true),
        ShortcutResolution::PendingChord { prevent_default: true }
    );
    reg.collect_active_packed_with_deadlines(40_000, &mut deadline_rules, &mut pending_dls);
    assert_eq!(pending_dls.len(), 3, "Shift+P (500ms), Space (1200ms), Escape (1200ms)");
    let blob = nativeview_shortcuts::ShortcutBindings::with_pending_deadlines(
        deadline_rules.clone(),
        pending_dls.clone(),
    );
    let mut words = Vec::new();
    assert!(<nativeview_shortcuts::ShortcutBindings as nativeview_store::FlatResource>::write_words(&blob, &mut words));
    assert!(<nativeview_shortcuts::ShortcutBindings as nativeview_store::FlatResource>::validate(&words));
    let validated = nativeview_store::ValidatedWords::<nativeview_shortcuts::ShortcutBindings>::try_new(&words).unwrap();
    let view = <nativeview_shortcuts::ShortcutBindings as nativeview_store::FlatResource>::view(validated);
    assert_eq!(view.pending_chord_count(), 3);
    let deadlines: Vec<u64> = (0..deadline_rules.len())
        .map(|i| view.pending_deadline_at(i))
        .collect();
    // At +500 ms (40_500): both 500 ms Shift+P and 1,200 ms Space are still active.
    assert!(ActiveShortcuts::slice_matches_prevent_default_at(
        &deadline_rules, &deadlines, &shift_p, PlatformKeyStyle::Apple, 40_500
    ));
    assert!(ActiveShortcuts::slice_matches_prevent_default_at(
        &deadline_rules, &deadlines, &space, PlatformKeyStyle::Apple, 40_500
    ));
    // At +700 ms (40_700): 500 ms Shift+P has expired, while 1,200 ms Space & Escape remain active!
    assert!(
        !ActiveShortcuts::slice_matches_prevent_default_at(
            &deadline_rules, &deadlines, &shift_p, PlatformKeyStyle::Apple, 40_700
        ),
        "expired 500 ms continuation must return false at 700 ms even while a 1,200 ms sibling lives"
    );
    assert!(
        ActiveShortcuts::slice_matches_prevent_default_at(
            &deadline_rules, &deadlines, &space, PlatformKeyStyle::Apple, 40_700
        ),
        "unexpired 1,200 ms continuation must still return true at 700 ms"
    );
    assert!(ActiveShortcuts::slice_matches_prevent_default_at(
        &deadline_rules, &deadlines, &esc, PlatformKeyStyle::Apple, 40_700
    ));
    // At +1,500 ms (41_500): all pending continuations and Escape cancel have expired.
    assert!(
        !ActiveShortcuts::slice_matches_prevent_default_at(
            &deadline_rules, &deadlines, &space, PlatformKeyStyle::Apple, 41_500
        ),
        "expired pending chord continuation must not preventDefault after its deadline"
    );
    assert!(!ActiveShortcuts::slice_matches_prevent_default_at(
        &deadline_rules, &deadlines, &esc, PlatformKeyStyle::Apple, 41_500
    ));
}
