//! Regression suite for the focused-control activation-key guard (`Enter` / `Space`) across
//! `ShortcutRegistry`, `ActiveShortcuts`, `PackedShortcutRule`, and `DirectShortcutsEngine`.

use std::hint::black_box;

use nativeview_shortcuts::direct::DirectShortcutsEngine;
use nativeview_shortcuts::spec::{
    KeyTrigger as WireKeyTrigger, ShortcutControlPolicy, ShortcutInput as WireShortcutInput,
    ShortcutInputPolicy, ShortcutSpec as WireShortcutSpec, ShortcutsHybrid,
};
use nativeview_shortcuts::{
    ActiveShortcuts, ModFlags, NamedShortcutKey, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput,
    ShortcutRegistry, ShortcutResolution, ShortcutSpec,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn all_unmodified_enter_and_space_variants_yield_to_focused_interactive_controls() {
    let mut reg = ShortcutRegistry::new();
    let scope = reg.push_scope(0, true, false);

    let named_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter),
    );
    let named_space = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Space),
    );
    let phys_enter = reg.register(
        scope,
        ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::Enter),
    );
    let phys_numpad_enter = reg.register(
        scope,
        ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::NumpadEnter),
    );
    let phys_space = reg.register(
        scope,
        ShortcutSpec::physical(ModFlags::EMPTY, PhysicalKeyCode::Space),
    );
    let char_space = reg.register(scope, ShortcutSpec::logical_char(ModFlags::EMPTY, ' '));

    let focused_inputs = [
        ShortcutInput {
            key: "Enter",
            code: "Enter",
            in_interactive_control: true,
            ..Default::default()
        },
        ShortcutInput {
            key: "Enter",
            code: "NumpadEnter",
            in_interactive_control: true,
            ..Default::default()
        },
        ShortcutInput {
            key: " ",
            code: "Space",
            in_interactive_control: true,
            ..Default::default()
        },
    ];

    let mut packed = Vec::new();
    reg.collect_active_packed(&mut packed);

    for input in &focused_inputs {
        assert_eq!(reg.resolve(input, PlatformKeyStyle::Apple), None);
        assert_eq!(reg.resolve(input, PlatformKeyStyle::Standard), None);
        assert_eq!(
            reg.resolve_ex(input, PlatformKeyStyle::Apple, 100, |_| true),
            ShortcutResolution::None
        );
        assert!(!ActiveShortcuts::slice_matches_prevent_default(
            &packed,
            input,
            PlatformKeyStyle::Apple,
        ));
    }

    // Without focused interactive control, page-wide bindings still fire normally.
    assert!(reg
        .resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                ..Default::default()
            },
            PlatformKeyStyle::Apple
        )
        .is_some());
    assert!(reg
        .resolve(
            &ShortcutInput {
                key: " ",
                code: "Space",
                ..Default::default()
            },
            PlatformKeyStyle::Apple
        )
        .is_some());
    let _ = (
        named_enter,
        named_space,
        phys_enter,
        phys_numpad_enter,
        phys_space,
        char_space,
    );
}

#[test]
fn modified_activation_keys_still_fire_on_focused_interactive_controls() {
    let mut reg = ShortcutRegistry::new();
    let scope = reg.push_scope(0, true, false);

    let cmd_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::PRIMARY, NamedShortcutKey::Enter),
    );
    let ctrl_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::CTRL, NamedShortcutKey::Enter),
    );
    let alt_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::ALT, NamedShortcutKey::Enter),
    );
    let cmd_space = reg.register(
        scope,
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::Space),
    );
    let alt_space = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::ALT, NamedShortcutKey::Space),
    );

    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                meta: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        Some(cmd_enter)
    );
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                ctrl: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        Some(ctrl_enter)
    );
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                alt: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Standard,
        ),
        Some(alt_enter)
    );
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: " ",
                code: "Space",
                meta: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        Some(cmd_space)
    );
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: " ",
                code: "Space",
                alt: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Standard,
        ),
        Some(alt_space)
    );
}

#[test]
fn direct_shortcuts_engine_and_zero_alloc_guard_respect_opt_in_override() {
    let mut engine = DirectShortcutsEngine::new();
    let scope = engine.push_scope(0, true, false);
    let default_enter = engine
        .register(
            scope,
            WireShortcutSpec {
                mods: 0,
                trigger: WireKeyTrigger::Named(NamedShortcutKey::Enter),
                input_policy: ShortcutInputPolicy::BlockInTextInput,
                control_policy: ShortcutControlPolicy::BlockOnInteractiveControl,
                prevent_default: true,
                allow_repeat: false,
            },
        )
        .expect("register default enter");

    let focused_enter = WireShortcutInput {
        key: "Enter".into(),
        code: "Enter".into(),
        ctrl: false,
        meta: false,
        shift: false,
        alt: false,
        repeat: false,
        in_text_input: false,
        in_interactive_control: true,
        is_composing: false,
        key_code: 13,
    };
    let unfocused_enter = WireShortcutInput {
        in_interactive_control: false,
        ..focused_enter.clone()
    };

    assert_eq!(
        engine.resolve(focused_enter.clone(), PlatformKeyStyle::Apple),
        None
    );
    assert_eq!(
        engine.resolve(unfocused_enter, PlatformKeyStyle::Apple),
        Some(default_enter)
    );

    // Explicit opt-in override fires even when focused on an interactive control.
    let opt_in_enter = engine
        .register(
            scope,
            WireShortcutSpec {
                mods: 0,
                trigger: WireKeyTrigger::Named(NamedShortcutKey::Enter),
                input_policy: ShortcutInputPolicy::BlockInTextInput,
                control_policy: ShortcutControlPolicy::AllowOnInteractiveControl,
                prevent_default: true,
                allow_repeat: false,
            },
        )
        .expect("register opt-in enter");
    assert_eq!(
        engine.resolve(focused_enter, PlatformKeyStyle::Apple),
        Some(opt_in_enter)
    );

    // Zero-allocation check on `ShortcutRegistry::resolve` with interactive-control guard active.
    let mut reg = ShortcutRegistry::new();
    let s = reg.push_scope(0, true, false);
    let _ = reg.register(
        s,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter),
    );
    let input = ShortcutInput {
        key: "Enter",
        code: "Enter",
        in_interactive_control: true,
        ..Default::default()
    };
    assert_eq!(reg.resolve(&input, PlatformKeyStyle::Apple), None);
    let (misses, allocs) = count_allocs(|| {
        let mut count = 0usize;
        for _ in 0..500 {
            if reg.resolve(black_box(&input), PlatformKeyStyle::Apple).is_none() {
                count += 1;
            }
        }
        count
    });
    assert_eq!(misses, 500);
    assert_eq!(allocs, 0, "focused-control guard hot path must allocate 0 bytes");
}

#[test]
fn shift_space_fires_on_focused_button_while_shift_enter_yields_and_ime_blocks_opt_in() {
    let mut reg = ShortcutRegistry::new();
    let scope = reg.push_scope(0, true, false);

    let shift_space = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::SHIFT, NamedShortcutKey::Space),
    );
    let _shift_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::SHIFT, NamedShortcutKey::Enter),
    );
    let opt_in_enter = reg.register(
        scope,
        ShortcutSpec::named(ModFlags::EMPTY, NamedShortcutKey::Enter)
            .allow_on_interactive_control(),
    );

    // Shift+Space is NOT a browser button activation key, so it fires on focused interactive controls.
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: " ",
                code: "Space",
                shift: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        Some(shift_space)
    );
    // Shift+Enter yields on focused interactive controls unless opted in.
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                shift: true,
                in_interactive_control: true,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        None
    );

    // Non-interactive focusable container (`tabindex="0"`, `in_interactive_control: false`) fires Enter.
    assert_eq!(
        reg.resolve(
            &ShortcutInput {
                key: "Enter",
                code: "Enter",
                in_interactive_control: false,
                ..Default::default()
            },
            PlatformKeyStyle::Apple,
        ),
        Some(opt_in_enter)
    );

    // IME composition (`is_composing` and `key_code == 229`) MUST block even when opted in!
    for ime in [
        ShortcutInput {
            key: "Enter",
            code: "Enter",
            is_composing: true,
            in_interactive_control: true,
            ..Default::default()
        },
        ShortcutInput {
            key: "Enter",
            code: "Enter",
            key_code: 229,
            in_interactive_control: true,
            ..Default::default()
        },
    ] {
        assert_eq!(
            reg.resolve(&ime, PlatformKeyStyle::Apple),
            None,
            "IME composition must block even allow_on_interactive_control shortcuts"
        );
    }
}
