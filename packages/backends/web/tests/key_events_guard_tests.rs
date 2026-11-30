use nve_abi::EventFlags;
use nve_backend_web::events::{
    is_hard_nav_anchor, is_same_origin_http_href, is_same_page_hash_href,
    should_intercept_anchor_click, WebEventState,
};
use nve_backend_web::key_events::{
    should_prevent_default_close_key, should_prevent_default_widget_key, ArrowAxes,
};
use nve_store::{ChangeSet, NodeId, NodeStore};
use nve_tables::tables::{register_core_tables, ShortcutBindings, Shortcuts};
use nve_tables::{ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutSpec};

#[test]
fn web_event_state_syncs_shortcut_bindings_and_matches_synchronously() {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut state = WebEventState::new();

    let rules = vec![
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
            .allow_in_text_input()
            .pack(),
        ShortcutSpec::logical_char(ModFlags::EMPTY, '/').pack(),
        ShortcutSpec::logical_char(ModFlags::PRIMARY, 'p')
            .prevent_default(false)
            .pack(),
    ];

    let provider = {
        let mut tx = store.tx();
        let p = tx.create();
        tx.set_children(NodeId::ROOT, &[p]);
        tx.edit::<Shortcuts>(p)
            .bindings(Some(ShortcutBindings::new(rules)));
        tx.commit_into(&mut changes);
        p
    };
    state.sync(&store, &changes, |_, _, _| {});
    assert_eq!(state.active_shortcuts.len(), 3);

    // Cyrillic physical KeyK with Meta on Apple matches and requests preventDefault!
    let cyrillic_cmd_k = ShortcutInput {
        key: "л",
        code: "KeyK",
        meta: true,
        in_text_input: true,
        ..Default::default()
    };
    assert!(state.matches_prevent_default_shortcut(&cyrillic_cmd_k, PlatformKeyStyle::Apple));
    assert!(!state.matches_prevent_default_shortcut(&cyrillic_cmd_k, PlatformKeyStyle::Standard));

    // Bare `/` prevented outside text input, NOT inside text input.
    let slash_out = ShortcutInput {
        key: "/",
        code: "Slash",
        in_text_input: false,
        ..Default::default()
    };
    let slash_in = ShortcutInput {
        in_text_input: true,
        ..slash_out
    };
    assert!(state.matches_prevent_default_shortcut(&slash_out, PlatformKeyStyle::Apple));
    assert!(!state.matches_prevent_default_shortcut(&slash_in, PlatformKeyStyle::Apple));

    // Rule with prevent_default: false does NOT trigger preventDefault.
    let cmd_p = ShortcutInput {
        key: "p",
        code: "KeyP",
        meta: true,
        ..Default::default()
    };
    assert!(!state.matches_prevent_default_shortcut(&cmd_p, PlatformKeyStyle::Apple));

    // Removing the Shortcuts provider clears active_shortcuts immediately.
    {
        let mut tx = store.tx();
        tx.set_children(NodeId::ROOT, &[]);
        tx.remove(provider);
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert!(state.active_shortcuts.is_empty());
    assert!(!state.matches_prevent_default_shortcut(&cyrillic_cmd_k, PlatformKeyStyle::Apple));
}

#[test]
fn widget_prevent_default_guards_scroll_and_never_breaks_native_button_or_browser_shortcuts() {
    let none = EventFlags::EMPTY;
    let cmd = EventFlags::MOD_META;
    let alt = EventFlags::MOD_ALT;

    // 1. Native <button> must NEVER preventDefault Space or Enter (native click handles it).
    assert!(!should_prevent_default_widget_key(
        " ",
        none,
        false,
        "BUTTON",
        Some("button"),
        false,
        ArrowAxes::NONE,
        true
    ));
    assert!(!should_prevent_default_widget_key(
        "Enter",
        none,
        false,
        "BUTTON",
        Some("button"),
        false,
        ArrowAxes::NONE,
        true
    ));

    // 2. Non-button ARIA controls prevent Space scroll when listening to KeyDown.
    for role in [
        "checkbox", "switch", "radio", "option", "tab", "menuitem", "slider", "combobox", "button",
    ] {
        assert!(
            should_prevent_default_widget_key(
                " ",
                none,
                false,
                "DIV",
                Some(role),
                false,
                ArrowAxes::NONE,
                true
            ),
            "role={role} must prevent Space page scroll"
        );
    }

    // 3. Cmd/Ctrl/Alt + ArrowLeft must NEVER be prevented (browser back navigation!).
    assert!(!should_prevent_default_widget_key(
        "ArrowLeft",
        cmd,
        false,
        "DIV",
        Some("tablist"),
        false,
        ArrowAxes::HORIZONTAL,
        true
    ));
    assert!(!should_prevent_default_widget_key(
        "ArrowLeft",
        alt,
        false,
        "DIV",
        Some("tablist"),
        false,
        ArrowAxes::HORIZONTAL,
        true
    ));

    // 4. Inside `<input role="combobox">`, prevent ONLY ArrowUp/ArrowDown, never ArrowLeft/Space!
    assert!(should_prevent_default_widget_key(
        "ArrowDown",
        none,
        true,
        "INPUT",
        Some("combobox"),
        false,
        ArrowAxes::VERTICAL,
        true
    ));
    assert!(!should_prevent_default_widget_key(
        "ArrowLeft",
        none,
        true,
        "INPUT",
        Some("combobox"),
        false,
        ArrowAxes::BOTH,
        true
    ));
    assert!(!should_prevent_default_widget_key(
        " ",
        none,
        true,
        "INPUT",
        Some("combobox"),
        false,
        ArrowAxes::VERTICAL,
        true
    ));

    // 5. RadioGroup arrow axes cover BOTH by default and respect aria-orientation.
    assert_eq!(
        ArrowAxes::of_widget("DIV", Some("radiogroup"), None, None),
        ArrowAxes::BOTH
    );
    assert_eq!(
        ArrowAxes::of_widget("DIV", Some("radiogroup"), Some("horizontal"), None),
        ArrowAxes::HORIZONTAL
    );
    assert!(should_prevent_default_widget_key(
        "ArrowDown",
        none,
        false,
        "DIV",
        Some("radio"),
        false,
        ArrowAxes::BOTH,
        true
    ));

    // 6. Slider PageUp/PageDown prevented; non-slider PageDown NOT prevented.
    assert!(should_prevent_default_widget_key(
        "PageUp",
        none,
        false,
        "DIV",
        Some("slider"),
        false,
        ArrowAxes::HORIZONTAL,
        true
    ));
    assert!(!should_prevent_default_widget_key(
        "PageUp",
        none,
        false,
        "DIV",
        Some("tablist"),
        false,
        ArrowAxes::HORIZONTAL,
        true
    ));

    // 7. Escape preventDefault follows the app's close request: a consumed Escape (no close
    // request: a nested popup closed) stops Chromium's CloseWatcher from closing an enclosing
    // <dialog>; an unconsumed (close request), undispatched or IME-composing one keeps its
    // native default.
    let (consumed, unconsumed, undispatched) = (Some(false), Some(true), None);
    assert!(should_prevent_default_close_key("Escape", false, none, consumed));
    assert!(should_prevent_default_close_key("GoBack", false, none, consumed));
    assert!(!should_prevent_default_close_key("Esc", false, none, consumed));
    assert!(!should_prevent_default_close_key("Escape", false, none, unconsumed));
    assert!(!should_prevent_default_close_key("Escape", false, none, undispatched));
    assert!(!should_prevent_default_close_key("Escape", false, cmd, consumed));
    assert!(!should_prevent_default_close_key("Escape", false, EventFlags::COMPOSING, consumed));
    assert!(!should_prevent_default_close_key("Enter", false, none, consumed));
    // A key a hook marked as its platform's close request (a TV remote's vendor Back) follows
    // the same rule, so a consumed one never also navigates browser history.
    assert!(should_prevent_default_close_key("XF86Back", true, none, consumed));
    assert!(!should_prevent_default_close_key("XF86Back", true, none, unconsumed));
    assert!(!should_prevent_default_close_key("Unidentified", true, cmd, consumed));
}

#[test]
fn anchor_and_href_helpers_preserve_existing_spa_boundaries() {
    assert!(is_hard_nav_anchor(Some("true")));
    assert!(is_hard_nav_anchor(Some(" TRUE ")));
    assert!(!is_hard_nav_anchor(None));
    assert!(!is_hard_nav_anchor(Some("false")));
    assert!(should_intercept_anchor_click(
        0, false, false, false, false, None, false
    ));
    assert!(is_same_page_hash_href(Some("#overview")));
    assert!(!is_same_page_hash_href(Some("/docs#overview")));
    let orig = Some("https://docs.example.com");
    assert!(is_same_origin_http_href(Some("/docs/quickstart"), orig));
    assert!(!is_same_origin_http_href(
        Some("https://github.com/org/repo"),
        orig
    ));
    assert!(!is_same_origin_http_href(Some("mailto:hi@example.com"), orig));
}

#[test]
fn matches_prevent_default_shortcut_respects_priority_shadowing() {
    use nve_backend_web::events::WebEventState;
    use nve_store::{ChangeSet, NodeId, NodeStore};
    use nve_tables::tables::{register_core_tables, ShortcutBindings, Shortcuts};
    use nve_tables::{
        ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
    };

    register_core_tables();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut reg = ShortcutRegistry::new();
    let base_scope = reg.push_scope(0, true, false);
    let _ = reg.register(
        base_scope,
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK),
    );
    let override_scope = reg.push_scope(10, true, false);
    let _ = reg.register(
        override_scope,
        ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK).prevent_default(false),
    );

    let owner = {
        let mut packed = Vec::new();
        reg.collect_active_packed(&mut packed);
        let mut tx = store.tx();
        let owner = tx.create();
        tx.set_resource(owner, Shortcuts::BINDINGS, Some(ShortcutBindings::new(packed)));
        tx.set_children(NodeId::ROOT, &[owner]);
        tx.commit_into(&mut changes);
        owner
    };

    let mut state = WebEventState::new();
    state.sync(&store, &changes, |_, _, _| {});
    let input = ShortcutInput {
        key: "k",
        code: "KeyK",
        meta: true,
        ..Default::default()
    };
    // Higher-priority scope explicitly sets prevent_default(false): MUST shadow lower scope!
    assert!(
        !state.matches_prevent_default_shortcut(&input, PlatformKeyStyle::Apple),
        "higher-priority prevent_default(false) rule must shadow lower prevent_default(true) rule"
    );

    // Deactivating override scope restores lower scope's prevent_default(true).
    reg.update_scope(override_scope, 10, false, false);
    {
        let mut packed = Vec::new();
        reg.collect_active_packed(&mut packed);
        let mut tx = store.tx();
        tx.set_resource(owner, Shortcuts::BINDINGS, Some(ShortcutBindings::new(packed)));
        tx.commit_into(&mut changes);
    }
    state.sync(&store, &changes, |_, _, _| {});
    assert!(state.matches_prevent_default_shortcut(&input, PlatformKeyStyle::Apple));
}
