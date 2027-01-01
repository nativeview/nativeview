use nativeview_abi::{EventFlags, KeyOutcome};
use nativeview_backend_web::{
    is_hard_nav_anchor, is_same_origin_http_href, is_same_page_hash_href, AnchorClick, AnchorClickDisposition,
};
use nativeview_tables::tables::KeyModifiers;
use nativeview_backend_web::key_events::{
    should_prevent_default_close_key, should_prevent_default_consumed_button_key,
    should_prevent_default_widget_key, ArrowAxes, ArrowOwner, ArrowOwnerFacts, ArrowOwnership,
};

#[test]
fn widget_prevent_default_guards_scroll_and_never_breaks_native_button_or_browser_shortcuts() {
    let none = EventFlags::EMPTY;
    let cmd = EventFlags::MOD_META;
    let alt = EventFlags::MOD_ALT;

    // 1. Native <button> and <button role="switch"> must NEVER preventDefault Space or Enter
    // (native click handles both Enter and Space).
    for role in [None, Some("button"), Some("switch")] {
        assert!(
            !should_prevent_default_widget_key(
                " ",
                none,
                false,
                "BUTTON",
                role,
                false,
                ArrowAxes::NONE,
                true
            ),
            "Space on <button role={role:?}> must keep native click"
        );
        assert!(
            !should_prevent_default_widget_key(
                "Enter",
                none,
                false,
                "BUTTON",
                role,
                false,
                ArrowAxes::NONE,
                true
            ),
            "Enter on <button role={role:?}> must keep native click"
        );
    }

    // 1b. Override-role <button> triggers (`checkbox`, `radio`, `tab`, `menuitem`) prevent default
    // on Space and Enter when listening to KeyDown so browser `<button>` click synthesis never
    // double-fires or activates checkboxes/radios on Enter. Shift+Space stays page-up scroll.
    for role in ["checkbox", "radio", "tab", "menuitem"] {
        assert!(
            should_prevent_default_widget_key(
                " ",
                none,
                false,
                "BUTTON",
                Some(role),
                false,
                ArrowAxes::NONE,
                true
            ),
            "Space on <button role={role}> must prevent native click double-fire"
        );
        assert!(
            should_prevent_default_widget_key(
                "Enter",
                none,
                false,
                "BUTTON",
                Some(role),
                false,
                ArrowAxes::NONE,
                true
            ),
            "Enter on <button role={role}> must prevent native click synthesis"
        );
        assert!(
            !should_prevent_default_widget_key(
                " ",
                EventFlags::MOD_SHIFT,
                false,
                "BUTTON",
                Some(role),
                false,
                ArrowAxes::NONE,
                true
            ),
            "Shift+Space on <button role={role}> must remain browser scroll"
        );
    }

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
    // Shift+Space is browser page-up scrolling, never ARIA widget activation.
    assert!(!should_prevent_default_widget_key(
        " ",
        EventFlags::MOD_SHIFT,
        false,
        "DIV",
        Some("button"),
        false,
        ArrowAxes::NONE,
        true
    ));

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
    let radiogroup = ArrowOwnerFacts {
        tag: "DIV",
        role: Some("radiogroup"),
        ..ArrowOwnerFacts::default()
    };
    assert_eq!(ArrowAxes::of_widget(&radiogroup), ArrowAxes::BOTH);
    assert_eq!(
        ArrowAxes::of_widget(&ArrowOwnerFacts {
            orientation: Some("horizontal"),
            ..radiogroup
        }),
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

    // 5b. Native `<input type=radio>` and `<input type=range>` own TV axes without triggering
    // `should_prevent_default_widget_key` even when an app attaches a `keydown` listener (or when
    // wrapped inside `role="radiogroup"`).
    let native_radio = ArrowOwnerFacts {
        tag: "INPUT",
        input_type: "radio",
        ..ArrowOwnerFacts::default()
    };
    let native_range = ArrowOwnerFacts {
        tag: "INPUT",
        input_type: "range",
        ..ArrowOwnerFacts::default()
    };
    let radio_own =
        ArrowOwnership::of_ancestors([ArrowOwner::of(&native_radio), ArrowOwner::of(&radiogroup)]);
    assert_eq!(radio_own.tv, ArrowAxes::BOTH);
    assert_eq!(radio_own.widget, ArrowAxes::NONE);
    for key in ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"] {
        assert!(
            !should_prevent_default_widget_key(
                key,
                none,
                false,
                "INPUT",
                None,
                false,
                radio_own.widget,
                true
            ),
            "native <input type=radio> must keep browser default for {key}"
        );
    }
    let range_own = ArrowOwnership::of_ancestors([ArrowOwner::of(&native_range)]);
    assert_eq!(range_own.tv, ArrowAxes::HORIZONTAL);
    assert_eq!(range_own.widget, ArrowAxes::NONE);
    for key in ["ArrowLeft", "ArrowRight", "Home", "End"] {
        assert!(
            !should_prevent_default_widget_key(
                key,
                none,
                false,
                "INPUT",
                None,
                false,
                range_own.widget,
                true
            ),
            "native <input type=range> must keep browser default for {key}"
        );
    }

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
    let (consumed, unconsumed, undispatched) =
        (Some(KeyOutcome::Consumed), Some(KeyOutcome::Unconsumed), None);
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
    // 7b. App-consumed Enter / unmodified Space on a native <button> suppresses browser click
    // synthesis (`DropdownMenu` trigger, `Pressable(SpaceOnly)`), while unconsumed keys, Shift+Space,
    // and non-button elements keep their native behavior.
    assert!(should_prevent_default_consumed_button_key("Enter", none, true, consumed));
    assert!(should_prevent_default_consumed_button_key(" ", none, true, consumed));
    assert!(!should_prevent_default_consumed_button_key("Enter", none, true, unconsumed));
    assert!(!should_prevent_default_consumed_button_key(" ", none, true, unconsumed));
    assert!(!should_prevent_default_consumed_button_key("Enter", none, true, undispatched));
    assert!(!should_prevent_default_consumed_button_key(" ", EventFlags::MOD_SHIFT, true, consumed));
    assert!(!should_prevent_default_consumed_button_key("Enter", cmd, true, consumed));
    assert!(!should_prevent_default_consumed_button_key("Enter", EventFlags::COMPOSING, true, consumed));
    assert!(!should_prevent_default_consumed_button_key("Enter", none, false, consumed));
    assert!(!should_prevent_default_consumed_button_key("a", none, true, consumed));
}

#[test]
fn anchor_and_href_helpers_preserve_existing_spa_boundaries() {
    assert!(is_hard_nav_anchor(Some("true")));
    assert!(is_hard_nav_anchor(Some(" TRUE ")));
    assert!(!is_hard_nav_anchor(None));
    assert!(!is_hard_nav_anchor(Some("false")));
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

const ORIGIN: Option<&str> = Some("https://docs.example.com");

fn click(href: &str) -> AnchorClick<'_> {
    AnchorClick { href: Some(href), page_origin: ORIGIN, contains_press: true, ..AnchorClick::default() }
}

#[test]
fn a_link_gives_a_plain_click_to_the_app_and_leaves_what_the_browser_does_itself() {
    use AnchorClickDisposition::{BrowserAndPress, BrowserOnly, InterceptAndPress};
    let page = click("/docs/getting-started/quickstart");
    let out = click("https://github.com/org/repo");
    let here = click("#overview");

    assert_eq!(page.disposition(), InterceptAndPress);
    assert_eq!(AnchorClick { target: Some("_self"), ..page }.disposition(), InterceptAndPress);
    assert_eq!(out.disposition(), BrowserAndPress, "the browser goes to another origin");
    assert_eq!(here.disposition(), InterceptAndPress);
    assert_eq!(AnchorClick { contains_press: false, ..here }.disposition(), BrowserAndPress);

    for link in [page, out, here] {
        for held in [KeyModifiers::META, KeyModifiers::CTRL, KeyModifiers::SHIFT, KeyModifiers::ALT] {
            assert_eq!(AnchorClick { held, ..link }.disposition(), BrowserOnly, "{held:?}");
        }
        assert_eq!(AnchorClick { button: 1, ..link }.disposition(), BrowserOnly);
        assert_eq!(AnchorClick { hard_nav: Some("true"), ..link }.disposition(), BrowserOnly);
        assert_eq!(AnchorClick { target: Some("_blank"), ..link }.disposition(), BrowserOnly);
        assert_eq!(AnchorClick { download: true, ..link }.disposition(), BrowserOnly);
    }
}

#[test]
fn a_link_takes_the_modifiers_it_names_and_no_others() {
    use AnchorClickDisposition::{BrowserOnly, InterceptAndPress};
    let (alt, shift, meta) = (KeyModifiers::ALT, KeyModifiers::SHIFT, KeyModifiers::META);
    for href in ["/docs", "#overview", "https://github.com/org/repo"] {
        let link = AnchorClick { taken: alt | shift, ..click(href) };
        for held in [alt, shift, alt | shift] {
            assert_eq!(AnchorClick { held, ..link }.disposition(), InterceptAndPress, "{href} {held:?}");
        }
        for held in [meta, alt | meta] {
            assert_eq!(AnchorClick { held, ..link }.disposition(), BrowserOnly, "{href} {held:?}");
        }
        assert_eq!(AnchorClick { held: alt, button: 1, ..link }.disposition(), BrowserOnly);
        assert_eq!(link.disposition(), click(href).disposition(), "a plain click is as before");
        // The browser would open a tab or save a file for the plain click. With Alt, the app acts.
        assert_eq!(AnchorClick { target: Some("_blank"), held: alt, ..link }.disposition(), InterceptAndPress);
        assert_eq!(AnchorClick { target: Some("_blank"), ..link }.disposition(), BrowserOnly);
    }
}
