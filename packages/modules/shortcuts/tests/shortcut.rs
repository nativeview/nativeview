use std::hint::black_box;

use nativeview_shortcuts::{
    ActiveShortcuts, KeyMatchKind, ModFlags, NamedShortcutKey, PackedShortcutRule, PhysicalKeyCode,
    PlatformKeyStyle, ShortcutBindings, ShortcutInput, ShortcutRegistry, ShortcutSpec, Shortcuts,
    MAX_SHORTCUT_BINDINGS,
};
use nativeview_store::wire::{WireDecoder, WireEncoder};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, NvTable, ValidatedWords};

use nativeview_test_support::count_allocs;
nativeview_test_support::install_counting_allocator!();

#[test]
fn physical_logical_named_shortcuts_handle_international_layouts_ime_and_scopes() {
    let mut reg = ShortcutRegistry::new();
    let root = reg.push_scope(0, true, false);
    let modal = reg.push_scope(10, false, true);

    let cmd_k = reg.register(
        root,
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).allow_in_text_input(),
    );
    let cmd_z = reg.register(root, ShortcutSpec::logical_char(ModFlags::PRIMARY, 'z'));
    let help_q = reg.register(root, ShortcutSpec::logical_char(ModFlags::EMPTY, '?'));
    let slash = reg.register(root, ShortcutSpec::logical_char(ModFlags::EMPTY, '/'));
    let digit1 = reg.register(root, ShortcutSpec::logical_char(ModFlags::EMPTY, '1'));
    let esc_modal = reg.register(
        modal,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape).allow_in_text_input(),
    );

    // 1. Cyrillic layout: `key = "л"`, `code = "KeyK"` matches physical `PRIMARY+KeyK` on Apple & Standard.
    let cyrillic_apple = ShortcutInput {
        key: "л",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&cyrillic_apple, PlatformKeyStyle::Apple), Some(cmd_k));
    assert_eq!(reg.resolve(&cyrillic_apple, PlatformKeyStyle::Standard), None);
    let cyrillic_std = ShortcutInput {
        key: "л",
        code: "KeyK",
        ctrl: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&cyrillic_std, PlatformKeyStyle::Standard), Some(cmd_k));

    // 2. Empty `code` falls back cleanly to ASCII `key`.
    let fallback = ShortcutInput {
        key: "k",
        code: "",
        meta: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&fallback, PlatformKeyStyle::Apple), Some(cmd_k));

    // 3. AZERTY/QWERTZ logical `Cmd+Z`: `key = "z"`, physical `code = "KeyW"` or `"KeyY"`.
    let azerty_z = ShortcutInput {
        key: "z",
        code: "KeyW",
        meta: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&azerty_z, PlatformKeyStyle::Apple), Some(cmd_z));

    // 4. Shifted punctuation (`?`) and AZERTY shifted digit (`1`) match logical shortcuts without requiring SHIFT in spec.
    let question = ShortcutInput {
        key: "?",
        code: "Slash",
        shift: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&question, PlatformKeyStyle::Apple), Some(help_q));
    let azerty_1 = ShortcutInput {
        key: "1",
        code: "Digit1",
        shift: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&azerty_1, PlatformKeyStyle::Apple), Some(digit1));

    // 5. Text input suppression vs allow_in_text_input.
    let slash_in_input = ShortcutInput {
        key: "/",
        code: "Slash",
        in_text_input: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&slash_in_input, PlatformKeyStyle::Apple), None);
    let slash_outside = ShortcutInput {
        in_text_input: false,
        ..slash_in_input
    };
    assert_eq!(reg.resolve(&slash_outside, PlatformKeyStyle::Apple), Some(slash));
    let cmd_k_in_input = ShortcutInput {
        in_text_input: true,
        ..cyrillic_apple
    };
    assert_eq!(reg.resolve(&cmd_k_in_input, PlatformKeyStyle::Apple), Some(cmd_k));

    // 6. IME composition suppression (`is_composing`, `key_code == 229`, `"Process"`, `"Dead"`).
    for ime in [
        ShortcutInput { is_composing: true, ..cyrillic_apple },
        ShortcutInput { key_code: 229, ..cyrillic_apple },
        ShortcutInput { key: "Process", ..cyrillic_apple },
        ShortcutInput { key: "Dead", ..cyrillic_apple },
    ] {
        assert_eq!(reg.resolve(&ime, PlatformKeyStyle::Apple), None);
    }

    // 7. Repeat suppression unless `allow_repeat`.
    let repeated = ShortcutInput { repeat: true, ..cyrillic_apple };
    assert_eq!(reg.resolve(&repeated, PlatformKeyStyle::Apple), None);

    // 8. Closed modal (`active: false`, `blocks_lower_scopes: true`) MUST NOT swallow background shortcuts!
    let mut packed = Vec::new();
    reg.collect_active_packed(&mut packed);
    assert_eq!(packed.len(), 5, "inactive modal scope must be omitted from packed rules");
    assert_eq!(reg.resolve(&cyrillic_apple, PlatformKeyStyle::Apple), Some(cmd_k));

    // 9. Opening modal (`active: true`, `blocks_lower_scopes: true`) blocks background shortcuts and exposes Escape.
    assert!(reg.update_scope(modal, 10, true, true));
    reg.collect_active_packed(&mut packed);
    assert_eq!(packed.len(), 1);
    assert_eq!(reg.resolve(&cyrillic_apple, PlatformKeyStyle::Apple), None);
    let esc = ShortcutInput { key: "Esc", code: "Escape", ..Default::default() };
    assert_eq!(reg.resolve(&esc, PlatformKeyStyle::Apple), Some(esc_modal));

    // 10. Portability guard rejects macOS ALT + ASCII letter LogicalChar.
    let bad_alt = ShortcutSpec::logical_char(ModFlags::ALT, 'a');
    assert!(bad_alt.validate_portable().is_err());
    let alt_a_input = ShortcutInput { key: "a", code: "KeyA", alt: true, ..Default::default() };
    assert!(!bad_alt.pack().matches(&alt_a_input, PlatformKeyStyle::Apple));
    assert!(bad_alt.pack().matches(&alt_a_input, PlatformKeyStyle::Standard));

    // 11. Formatting hints on Apple vs Standard.
    let mut hint = String::new();
    ShortcutSpec::physical(ModFlags::PRIMARY | ModFlags::SHIFT, PhysicalKeyCode::KeyP)
        .format_into(PlatformKeyStyle::Apple, &mut hint);
    assert_eq!(hint, "⇧⌘P");
    hint.clear();
    ShortcutSpec::physical(ModFlags::PRIMARY | ModFlags::SHIFT, PhysicalKeyCode::KeyP)
        .format_into(PlatformKeyStyle::Standard, &mut hint);
    assert_eq!(hint, "Ctrl+Shift+P");
}

#[test]
fn shortcut_resolve_and_collect_are_strictly_zero_allocation() {
    let mut reg = ShortcutRegistry::new();
    let scope = reg.push_scope(0, true, false);
    for i in 0..16u8 {
        let code = PhysicalKeyCode::try_from_u8(1 + i).unwrap();
        reg.register(scope, ShortcutSpec::physical(ModFlags::PRIMARY, code));
    }
    let hit = ShortcutInput {
        key: "k",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };
    let miss = ShortcutInput {
        key: "z",
        code: "KeyZ",
        meta: true,
        ..Default::default()
    };
    let mut scratch = Vec::with_capacity(32);

    // Positive control probe: prove CountingAlloc catches real heap allocations.
    let (_, probe_allocs) = count_allocs(|| black_box(vec![1u8; 64]).len());
    assert!(probe_allocs >= 1, "positive control must detect >= 1 allocation");

    // Warm up once, then measure 1,000 resolutions + collect_active_packed.
    assert!(reg.resolve(&hit, PlatformKeyStyle::Apple).is_some());
    reg.collect_active_packed(&mut scratch);

    let (hits, allocs) = count_allocs(|| {
        let mut h = 0usize;
        for _ in 0..1000 {
            h += usize::from(reg.resolve(black_box(&hit), PlatformKeyStyle::Apple).is_some());
            h += usize::from(reg.resolve(black_box(&miss), PlatformKeyStyle::Apple).is_none());
            reg.collect_active_packed(&mut scratch);
        }
        h
    });
    assert_eq!(hits, 2000);
    assert_eq!(allocs, 0, "ShortcutRegistry hot paths must perform 0 allocations");
}

#[test]
fn shortcut_bindings_resource_rejects_hostile_words_and_roundtrips_nv02_wire() {
    let _ = Shortcuts::slot();
    let rules = vec![
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
            .allow_in_text_input()
            .pack(),
        ShortcutSpec::logical_char(ModFlags::EMPTY, '?').pack(),
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Escape).pack(),
    ];
    let bindings = ShortcutBindings::new(rules.clone());
    let mut words = Vec::new();
    assert!(bindings.write_words(&mut words));
    assert!(ShortcutBindings::validate(&words));
    let validated = ValidatedWords::<ShortcutBindings>::try_new(&words).unwrap();
    let view = ShortcutBindings::view(validated);
    assert_eq!(view.len(), 3);
    assert_eq!(view.to_owned().rules, rules);

    // Hostile vectors: empty, truncated, trailing, > MAX, reserved bits, bad kind, invalid char, None physical.
    assert!(!ShortcutBindings::validate(&[]));
    assert!(!ShortcutBindings::validate(&[1, rules[0].meta]));
    assert!(!ShortcutBindings::validate(&[0, 123]));
    assert!(!ShortcutBindings::validate(&[(MAX_SHORTCUT_BINDINGS as u32) + 1]));
    // Reserved bit set in meta (bits 5..8 and 14..16; bit 13 is `BIT_ALLOW_ON_INTERACTIVE_CONTROL`).
    assert!(!ShortcutBindings::validate(&[1, rules[0].meta | (1 << 5), 0]));
    assert!(!ShortcutBindings::validate(&[1, rules[0].meta | (1 << 14), 0]));
    // Invalid kind = 3.
    assert!(!ShortcutBindings::validate(&[1, 3 << PackedShortcutRule::KIND_SHIFT, 0]));
    // Invalid Unicode scalar for LogicalChar.
    assert!(!ShortcutBindings::validate(&[1, 0, 0xD800]));
    // Control char for LogicalChar.
    assert!(!ShortcutBindings::validate(&[1, 0, 0x07]));
    // PhysicalCode with PhysicalKeyCode::None (0).
    assert!(!ShortcutBindings::validate(&[
        1,
        (KeyMatchKind::PhysicalCode.as_u8() as u32) << PackedShortcutRule::KIND_SHIFT,
        0
    ]));

    // Full NV02 store wire roundtrip via `Shortcuts` table.
    nativeview_shortcuts::register_shortcuts_tables();
    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = src.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Shortcuts>(n).bindings(Some(&bindings));
        tx.commit_into(&mut changes);
        n
    };
    let mut enc = WireEncoder::default();
    let mut frame = Vec::new();
    enc.encode(&src, &changes, &mut frame);

    let mut dst = NodeStore::replica();
    let mut dec = WireDecoder::default();
    let mut dst_tx = dst.tx();
    dec.apply(&mut dst_tx, &frame).expect("wire decode Shortcuts");
    let mut dst_changes = ChangeSet::default();
    dst_tx.commit_into(&mut dst_changes);
    let row = dst.try_row::<Shortcuts>(n).expect("Shortcuts row");
    let decoded = dst
        .resource::<ShortcutBindings>(row.bindings())
        .expect("ShortcutBindings view");
    assert_eq!(decoded.to_owned().rules, rules);
}

#[test]
fn active_shortcuts_ignore_detached_subtrees_and_restore_on_reattach() {
    nativeview_shortcuts::register_shortcuts_tables();
    let cmd_k_rule = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).pack();
    let bindings = ShortcutBindings::new(vec![cmd_k_rule]);
    let cmd_k = ShortcutInput {
        key: "k",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };

    // O(1) unused fast path: reparenting children when no `Shortcuts` rows exist allocates 0 bytes.
    let mut unused_store = NodeStore::new();
    let mut unused_changes = ChangeSet::default();
    let mut unused_active = ActiveShortcuts::new();
    let (u_a, u_b) = {
        let mut tx = unused_store.tx();
        let a = tx.create();
        let b = tx.create();
        tx.set_children(NodeId::ROOT, &[a, b]);
        tx.commit_into(&mut unused_changes);
        (a, b)
    };
    unused_active.sync(&unused_store, &unused_changes);
    {
        let mut tx = unused_store.tx();
        tx.set_children(NodeId::ROOT, &[u_b, u_a]);
        tx.commit_into(&mut unused_changes);
    }
    let (_, unused_allocs) = count_allocs(|| {
        unused_active.sync(&unused_store, &unused_changes);
    });
    assert_eq!(unused_allocs, 0);
    assert!(unused_active.is_empty());

    // Attached subtree -> active; detached live subtree -> silent; re-attached -> active again.
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut active = ActiveShortcuts::new();
    let (panel, provider) = {
        let mut tx = store.tx();
        let panel = tx.create();
        let provider = tx.create();
        tx.edit::<Shortcuts>(provider).bindings(Some(&bindings));
        tx.set_children(panel, &[provider]);
        tx.set_children(NodeId::ROOT, &[panel]);
        tx.commit_into(&mut changes);
        (panel, provider)
    };
    active.sync(&store, &changes);
    assert_eq!(active.len(), 1);
    assert!(active.matches_prevent_default(&cmd_k, PlatformKeyStyle::Apple));

    // Detach ancestor `panel` (keeps `provider` live with its `Shortcuts` row intact).
    {
        let mut tx = store.tx();
        tx.detach_child(panel);
        tx.commit_into(&mut changes);
    }
    assert!(store.is_live(provider) && !store.is_connected(provider));
    assert!(changes.table(Shortcuts::slot()).is_none());
    assert!(changes.removed.is_empty());
    assert!(!changes.children.is_empty());
    active.sync(&store, &changes);
    assert!(active.is_empty(), "detached Shortcuts owner must stop firing");
    assert!(!active.matches_prevent_default(&cmd_k, PlatformKeyStyle::Apple));

    // Re-attach `panel`: shortcuts automatically become active again on sync.
    {
        let mut tx = store.tx();
        tx.append_child(NodeId::ROOT, panel);
        tx.commit_into(&mut changes);
    }
    assert!(store.is_connected(provider));
    active.sync(&store, &changes);
    assert_eq!(active.len(), 1);
    assert!(active.matches_prevent_default(&cmd_k, PlatformKeyStyle::Apple));
}
