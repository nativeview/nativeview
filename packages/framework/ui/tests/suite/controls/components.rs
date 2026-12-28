//! Deep end-to-end integration tests rendering all 15 `nativeview-ui` components through real
//! `ReactiveSurface` + `HeadlessBackend`, verifying layout bounds, theme switching, explicit
//! style resets, interactive events, ARIA attributes, focus trapping, roving focus, toasts,
//! and 100,000-row virtualized list slicing.

use crate::common;

use std::borrow::Cow;
use std::collections::BTreeMap;

use common::UiHarness;
use nativeview_abi::FlexAlign;
use nativeview_tables::tables::FlexWrap;
use nativeview_interop::{ColorScheme, ContrastLevel, ThemeContext};
use nativeview_reactive::{Callback, LocalSignal, ReadSignal, Signal};
use nativeview_ui::prelude::*;
use nativeview_ui::{Orientation, UiDensity};
use nativeview_view::{component, view, AnyView, ChildrenFn, Node, Text, View};

fn island_theme() -> Theme {
    Theme::from_theme_context(
        &ThemeContext {
            color_scheme: None,
            contrast: ContrastLevel::Standard,
            accent_rgba: 0x10B9_81FF,
            tokens: BTreeMap::new(),
        },
        ColorScheme::Dark,
        Skin::Precision,
    )
}

fn layout_actions_theme_app() -> impl View {
    let mode = Signal::new(0u8);
    let btn_disabled = Signal::new(true);
    let btn_loading = Signal::new(false);
    let presses = Signal::new(0u32);

    let theme = move || match mode.get() {
        0 => Theme::LIGHT,
        1 => Theme::DARK,
        2 => Theme::HIGH_CONTRAST_LIGHT,
        3 => Theme::HIGH_CONTRAST_DARK.with_density(UiDensity::Compact),
        _ => island_theme(),
    };

    let press_count = Text(move || presses.get().to_string()).test_id("press-count");

    view! {
        ThemeProvider(theme: theme) {
            Col(test_id: "root-col", padding: 16.0, gap: 10.0) {
                Row(test_id: "controls-row", gap: 8.0) {
                    Button(
                        test_id: "cycle-theme",
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Sm,
                        on_press: move |()| mode.set((mode.get() + 1) % 5),
                    ) {
                        Text("Theme")
                    }
                    Button(
                        test_id: "toggle-disabled",
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        on_press: move |()| btn_disabled.update(|b| *b = !*b),
                    ) {
                        Text("ToggleDisabled")
                    }
                    Button(
                        test_id: "toggle-loading",
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Sm,
                        on_press: move |()| btn_loading.update(|b| *b = !*b),
                    ) {
                        Text("ToggleLoading")
                    }
                }
                Separator(test_id: "sep-h")
                Stack(test_id: "cards-stack", direction: Orientation::Horizontal) {
                    Card(test_id: "card-elevated", variant: CardVariant::Elevated) {
                        Button(
                            test_id: "primary-btn",
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Lg,
                            disabled: btn_disabled,
                            loading: btn_loading,
                            on_press: move |()| presses.update(|n| *n += 1),
                        ) {
                            Text("Save")
                        }
                        IconButton(
                            test_id: "icon-btn",
                            accessibility_label: "Close panel",
                            icon: "x",
                            variant: ButtonVariant::Destructive,
                            size: ButtonSize::Md,
                            on_press: move |()| presses.update(|n| *n += 10),
                        )
                    }
                    Card(test_id: "card-outlined", variant: CardVariant::Outlined) {
                        Badge(test_id: "badge-neutral", variant: BadgeVariant::Neutral, label: "Idle")
                        Badge(test_id: "badge-accent", variant: BadgeVariant::Accent, label: "Beta")
                        Badge(test_id: "badge-success", variant: BadgeVariant::Success, label: "OK")
                        Badge(test_id: "badge-warning", variant: BadgeVariant::Warning, label: "Warn")
                        Badge(test_id: "badge-danger", variant: BadgeVariant::Danger, label: "Err")
                    }
                }
                {press_count}
            }
        }
    }
}

#[test]
fn layout_actions_theme_switching_and_explicit_style_resets() {
    let mut h = UiHarness::new(layout_actions_theme_app);

    let sep = h.find("sep-h");
    assert_eq!(h.raw_str(sep, "accessibilityRole"), Some("separator"));
    assert_eq!(h.backend.layout_of(sep).unwrap().height, 1.0);

    let card_el = h.find("card-elevated");
    let card_out = h.find("card-outlined");
    assert!(h.backend.layout_of(card_el).unwrap().width > 0.0);
    assert!(h.backend.layout_of(card_el).unwrap().height > 0.0);
    assert_ne!(h.raw_str(card_el, "box-shadow"), Some("none"));
    assert_eq!(h.raw_str(card_out, "box-shadow"), Some("none"));

    let icon = h.find("icon-btn");
    assert_eq!(h.raw_str(icon, "accessibilityRole"), Some("button"));
    assert_eq!(h.raw_str(icon, "accessibilityLabel"), Some("Close panel"));
    assert!(
        h.backend.layout_of(icon).unwrap().width >= 36.0,
        "IconButton preserves min_width_px(36.0) without fixed-width clamping"
    );
    assert_eq!(h.backend.layout_of(icon).unwrap().height, 36.0);

    // Primary button starts disabled: no press/keydown listeners attached, opacity=0.5, no redundant tabIndex.
    let btn = h.find("primary-btn");
    assert_eq!(h.raw_str(btn, "accessibilityRole"), Some("button"));
    assert_eq!(h.raw_bool(btn, "disabled"), Some(true));
    assert_eq!(h.raw_str(btn, "tabIndex"), None);
    assert!((h.opacity(btn) - 0.5).abs() < 1e-3);

    let mut blocked_batch = nativeview_abi::EventBatchBuf::new();
    h.push_press(&mut blocked_batch, "primary-btn");
    h.push_keydown(&mut blocked_batch, "primary-btn", "Enter", false);
    h.push_keydown(&mut blocked_batch, "primary-btn", " ", false);
    assert!(!h.dispatch_events(blocked_batch.as_validated()));
    assert_eq!(h.text_of("press-count"), "0");

    // Re-enable button -> explicit style reset restores opacity=1.0 while keeping native focusability.
    h.press("toggle-disabled");
    let btn = h.find("primary-btn");
    assert_eq!(h.raw_bool(btn, "disabled"), Some(false));
    assert_eq!(h.raw_str(btn, "tabIndex"), None);
    assert!((h.opacity(btn) - 1.0).abs() < 1e-3);

    // Declarative pseudo-states & cursor replace legacy focus-signal hacks.
    assert_eq!(
        h.cursor(btn),
        Some(nativeview_tables::interaction::CursorKind::Pointer)
    );
    assert!(h.has_state_rule(btn, nativeview_tables::interaction::InteractionState::HOVER));
    assert!(h.has_state_rule(btn, nativeview_tables::interaction::InteractionState::ACTIVE));
    assert!(h.has_state_rule(
        btn,
        nativeview_tables::interaction::InteractionState::FOCUS_VISIBLE
    ));
    assert!(h.has_state_rule(
        btn,
        nativeview_tables::interaction::InteractionState::DISABLED
    ));
    assert_eq!(h.border_width(btn), 1.0);

    // Press, Enter, Space, and IconButton Enter activation.
    h.press("primary-btn");
    h.keydown("primary-btn", "Enter", false);
    h.keydown("primary-btn", "Space", false);
    h.keydown("icon-btn", "Enter", false);
    assert_eq!(h.text_of("press-count"), "13");

    // Loading blocks activation and sets opacity=0.5; clearing resets opacity=1.0.
    h.press("toggle-loading");
    let mut loading_batch = nativeview_abi::EventBatchBuf::new();
    h.push_press(&mut loading_batch, "primary-btn");
    assert!(!h.dispatch_events(loading_batch.as_validated()));
    assert_eq!(h.text_of("press-count"), "13");
    assert!((h.opacity(btn) - 0.5).abs() < 1e-3);
    h.press("toggle-loading");
    assert!((h.opacity(btn) - 1.0).abs() < 1e-3);

    // Theme switching: light -> dark -> high_contrast_light -> high_contrast_dark -> ThemeContext.
    assert_eq!(h.bg(card_el), Theme::LIGHT.surface.raised);
    h.press("cycle-theme");
    assert_eq!(h.bg(card_el), Theme::DARK.surface.raised);
    h.press("cycle-theme");
    assert_eq!(h.border_width(card_el), 2.0);
    assert_eq!(h.raw_str(card_el, "box-shadow"), Some("none"));
    h.press("cycle-theme");
    assert_eq!(h.bg(card_el), Theme::HIGH_CONTRAST_DARK.surface.raised);
    h.press("cycle-theme");
    // ThemeContext with `color_scheme: None` follows the OS (dark) and applies the island accent.
    assert_eq!(h.bg(card_el), Theme::DARK.surface.raised);
    assert_eq!(h.bg(btn), island_theme().status.accent.solid);
    assert_ne!(
        island_theme().status.accent.solid,
        Theme::DARK.status.accent.solid
    );
}

fn forms_app() -> impl View {
    let name = LocalSignal::new(String::from("Ada"));
    let show_error = Signal::new(false);
    let read_only = Signal::new(false);
    let agreed = Signal::new(false);
    let mixed = Signal::new(true);
    let enabled = Signal::new(false);
    let sw_disabled = Signal::new(false);

    let form_state =
        Text(move || format!("{}|{}|{}", name.get(), agreed.get(), enabled.get()))
            .test_id("form-state");

    view! {
        ThemeProvider(theme: Theme::LIGHT) {
            Col(padding: 12.0) {
                Input(
                    id: "email",
                    test_id: "email-input",
                    label: "Email",
                    helper_text: "Work address",
                    error: move || if show_error.get() { Some(Cow::Borrowed("Invalid email")) } else { None },
                    value: move || Cow::Owned(name.get()),
                    read_only: read_only,
                    secure: true,
                    multiline: false,
                    on_change: move |v: String| name.set(v),
                )
                Checkbox(
                    test_id: "terms-cb",
                    label: "Accept terms",
                    checked: move || if mixed.get() {
                        CheckboxState::Indeterminate
                    } else {
                        CheckboxState::from(agreed.get())
                    },
                    on_change: move |next: bool| {
                        mixed.set(false);
                        agreed.set(next);
                    },
                )
                Switch(
                    test_id: "alerts-sw",
                    label: "Alerts",
                    checked: enabled,
                    disabled: sw_disabled,
                    on_change: move |next: bool| enabled.set(next),
                )
                Button(test_id: "toggle-err", on_press: move |()| show_error.update(|b| *b = !*b)) {
                    Text("Err")
                }
                Button(test_id: "toggle-ro", on_press: move |()| read_only.update(|b| *b = !*b)) {
                    Text("RO")
                }
                Button(test_id: "toggle-sw-dis", on_press: move |()| sw_disabled.update(|b| *b = !*b)) {
                    Text("Dis")
                }
                {form_state}
            }
        }
    }
}

#[test]
fn form_controls_aria_events_and_style_resets() {
    let mut h = UiHarness::new(forms_app);

    let inp = h.find("email-input");
    assert_eq!(h.raw_str(inp, "accessibilityRole"), Some("textbox"));
    assert_eq!(h.raw_str(inp, "ariaLabelledBy"), Some("email-label"));
    assert_eq!(h.raw_str(inp, "ariaDescribedBy"), Some("email-helper"));
    assert_eq!(h.raw_bool(inp, "secureTextEntry"), Some(true));

    assert_eq!(h.raw_str(h.find("email-label"), "id"), Some("email-label"));
    assert_eq!(
        h.raw_str(h.find("email-helper"), "id"),
        Some("email-helper")
    );
    assert_eq!(
        h.cursor(inp),
        Some(nativeview_tables::interaction::CursorKind::Text)
    );
    assert!(h.has_state_rule(inp, nativeview_tables::interaction::InteractionState::HOVER));
    assert!(h.has_state_rule(inp, nativeview_tables::interaction::InteractionState::FOCUS));
    assert!(h.has_state_rule(
        inp,
        nativeview_tables::interaction::InteractionState::FOCUS_VISIBLE
    ));
    assert!(h.has_state_rule(
        inp,
        nativeview_tables::interaction::InteractionState::DISABLED
    ));
    assert_eq!(h.border_width(inp), 1.0);

    h.press("toggle-err");
    assert_eq!(h.raw_str(inp, "ariaDescribedBy"), Some("email-error"));
    assert_eq!(
        h.border_width(inp),
        1.0,
        "error changes the border color, never its width"
    );
    h.press("toggle-err");
    assert_eq!(h.raw_str(inp, "ariaDescribedBy"), Some("email-helper"));
    assert_eq!(h.border_width(inp), 1.0);

    h.text_change("email-input", "ada@nv.dev");
    assert_eq!(h.text_of("form-state"), "ada@nv.dev|false|false");
    h.press("toggle-ro");
    h.text_change("email-input", "blocked");
    assert_eq!(h.text_of("form-state"), "ada@nv.dev|false|false");

    let cb = h.find("terms-cb");
    assert_eq!(h.raw_str(cb, "accessibilityRole"), Some("checkbox"));
    assert_eq!(h.raw_str(cb, "ariaChecked"), Some("mixed"));
    h.keydown("terms-cb", " ", false);
    assert_eq!(h.raw_str(cb, "ariaChecked"), Some("true"));
    h.press("terms-cb");
    assert_eq!(h.raw_str(cb, "ariaChecked"), Some("false"));

    let sw = h.find("alerts-sw");
    assert_eq!(h.raw_str(sw, "accessibilityRole"), Some("switch"));
    assert_eq!(h.raw_str(sw, "ariaChecked"), Some("false"));
    h.keydown("alerts-sw", "Enter", false);
    assert_eq!(h.raw_str(sw, "ariaChecked"), Some("true"));
    h.keydown("alerts-sw", "Space", false);
    assert_eq!(h.raw_str(sw, "ariaChecked"), Some("false"));

    // Disabled dims the track and the label (each part, so an OS-native switch, which dims
    // itself, composes the same label without dimming twice).
    let dimmed = |h: &UiHarness| h.children_of(sw).iter().take(2).map(|&n| h.opacity(n)).collect::<Vec<_>>();
    h.press("toggle-sw-dis");
    assert_eq!(dimmed(&h), [0.5, 0.5]);
    let mut sw_batch = nativeview_abi::EventBatchBuf::new();
    h.push_press(&mut sw_batch, "alerts-sw");
    assert!(!h.dispatch_events(sw_batch.as_validated()));
    assert_eq!(h.raw_str(sw, "ariaChecked"), Some("false"));
    h.press("toggle-sw-dis");
    assert_eq!(dimmed(&h), [1.0, 1.0]);
}

#[component]
fn ToastControls() -> impl View {
    let toast = use_toast();
    view! {
        Row {
            Button(
                test_id: "push-info-toast",
                on_press: move |()| {
                    toast.push(
                        ToastOptions::new("Saved")
                            .with_description("Draft synced")
                            .with_variant(ToastVariant::Info)
                            .with_duration_ms(Some(1000)),
                    );
                },
            ) {
                Text("InfoToast")
            }
            Button(
                test_id: "push-danger-toast",
                on_press: move |()| {
                    toast.push(
                        ToastOptions::new("Failed")
                            .with_variant(ToastVariant::Danger)
                            .with_duration_ms(None),
                    );
                },
            ) {
                Text("DangerToast")
            }
            Button(
                test_id: "tick-toasts",
                on_press: move |()| {
                    toast.tick(1200);
                },
            ) {
                Text("Tick")
            }
        }
    }
}

fn navigation_and_overlays_app() -> impl View {
    let dialog_open = Signal::new(false);
    let popover_open = Signal::new(false);
    let menu_open = Signal::new(false);
    let last_focus = LocalSignal::new(String::from("none"));
    let last_menu_item = LocalSignal::new(String::from("none"));

    let menu_items = vec![
        MenuItem::new("edit", "Edit"),
        MenuItem::new("archive", "Archive").disabled(true),
        MenuItem::new("delete", "Delete").destructive(true),
    ];

    let overlay_log =
        Text(move || format!("{}|{}", last_focus.get(), last_menu_item.get()))
            .test_id("overlay-log");

    let pop = Popover::builder()
        .test_id("info-pop")
        .open(popover_open)
        .trigger_label("Info")
        .on_open_change(move |v: bool| popover_open.set(v))
        .children(ChildrenFn::new(|| {
            AnyView::new(Text("Popover content").test_id("pop-body"))
        }))
        .build();

    let modal = Modal::builder()
        .test_id("confirm-dlg")
        .open(dialog_open)
        .title("Confirm Action")
        .description("Are you sure?")
        .previous_focus("open-dialog")
        .on_focus_change(move |f: Option<String>| {
            last_focus.set(f.unwrap_or_else(|| "none".into()));
        })
        .on_close(move |()| dialog_open.set(false))
        .children(ChildrenFn::new(|| {
            AnyView::new((
                Text("Dialog Body"),
                Button::builder()
                    .id("dlg-cancel")
                    .test_id("dlg-cancel")
                    .children(AnyView::new(Text("Cancel")))
                    .build(),
                Button::builder()
                    .id("dlg-ok")
                    .test_id("dlg-ok")
                    .children(AnyView::new(Text("OK")))
                    .build(),
            ))
        }))
        .build();

    view! {
        ThemeProvider(theme: Theme::DARK) {
            ToastProvider(test_id: "toasts") {
                Col(padding: 12.0, gap: 12.0) {
                    TabsRoot(default_value: "one", id_prefix: "demo") {
                        TabList(test_id: "demo-tablist") {
                            TabTrigger(value: "one") { Text("One") }
                            TabTrigger(value: "two", disabled: true) { Text("Two") }
                            TabTrigger(value: "three") { Text("Three") }
                            TabTrigger(value: "four") { Text("Four") }
                        }
                        TabPanel(value: "one") { Text("Panel One") }
                        TabPanel(value: "three") { Text("Panel Three") }
                        TabPanel(value: "four") { Text("Panel Four") }
                    }
                    Row {
                        Button(
                            test_id: "open-dialog",
                            on_press: move |()| dialog_open.set(true),
                        ) {
                            Text("Open")
                        }
                        {pop}
                        Tooltip(
                            test_id: "help-tip",
                            content: "Helpful hint",
                            trigger: nativeview_ui::TooltipTrigger::Wrapper,
                        ) {
                            Text("Hover me")
                        }
                        DropdownMenu(
                            test_id: "actions-dd",
                            open: menu_open,
                            trigger_label: "Actions",
                            items: menu_items,
                            on_open_change: move |v: bool| menu_open.set(v),
                            on_select: move |id: String| last_menu_item.set(id),
                        )
                    }
                    {modal}
                    {overlay_log}
                    ToastControls()
                }
            }
        }
    }
}

#[test]
fn tabs_overlays_dropdown_and_toasts_end_to_end() {
    let mut h = UiHarness::new(navigation_and_overlays_app);

    // 1. Tabs: ARIA roles, roving tabindex, skipping disabled tab "two".
    let t1 = h.find("demo-tab-one");
    assert_eq!(h.raw_str(t1, "accessibilityRole"), Some("tab"));
    assert_eq!(h.raw_str(t1, "ariaSelected"), Some("true"));
    assert_eq!(h.raw_str(t1, "ariaControls"), Some("demo-panel-one"));
    assert_eq!(h.raw_str(t1, "tabIndex"), Some("0"));
    assert!(h.maybe_find("demo-panel-one").is_some());
    assert!(h.maybe_find("demo-panel-three").is_none());

    h.keydown("demo-tab-one", "ArrowRight", false);
    assert_eq!(
        h.raw_str(h.find("demo-tab-three"), "ariaSelected"),
        Some("true")
    );
    assert_eq!(h.raw_str(h.find("demo-tab-three"), "tabIndex"), Some("0"));
    assert_eq!(h.raw_str(h.find("demo-tab-one"), "tabIndex"), Some("-1"));
    assert_eq!(
        h.raw_str(h.find("demo-panel-three"), "ariaLabelledBy"),
        Some("demo-tab-three")
    );
    h.keydown("demo-tab-three", "End", false);
    assert_eq!(
        h.raw_str(h.find("demo-tab-four"), "ariaSelected"),
        Some("true")
    );
    h.keydown("demo-tab-four", "ArrowRight", false);
    assert_eq!(
        h.raw_str(h.find("demo-tab-one"), "ariaSelected"),
        Some("true")
    );

    // 2. Dialog/Modal: FocusTrap wrap-around, Escape restore, backdrop dismiss.
    assert!(h.maybe_find("confirm-dlg").is_none());
    h.press("open-dialog");
    let dlg = h.find("confirm-dlg");
    assert_eq!(h.raw_str(dlg, "accessibilityRole"), Some("dialog"));
    assert_eq!(h.raw_str(dlg, "ariaModal"), Some("true"));
    assert_eq!(h.raw_str(dlg, "ariaLabelledBy"), Some("confirm-dlg-title"));
    assert_eq!(
        h.raw_str(dlg, "ariaDescribedBy"),
        Some("confirm-dlg-description")
    );
    assert_eq!(h.raw_str(dlg, "ariaControls"), Some("dlg-cancel"));
    h.render();
    assert_eq!(h.text_of("overlay-log"), "dlg-cancel|none");

    h.keydown("confirm-dlg", "Tab", false);
    assert_eq!(h.text_of("overlay-log"), "dlg-ok|none");
    h.keydown("confirm-dlg", "Tab", false);
    assert_eq!(h.text_of("overlay-log"), "dlg-cancel|none");
    h.keydown("confirm-dlg", "Tab", true);
    assert_eq!(h.text_of("overlay-log"), "dlg-ok|none");

    h.keydown("confirm-dlg", "Escape", false);
    assert!(h.maybe_find("confirm-dlg").is_none());
    assert_eq!(h.text_of("overlay-log"), "open-dialog|none");

    h.press("open-dialog");
    // Top-layer Modal overlay carries `OverlayLayer::Modal` + `OPEN | BACKDROP_SCRIM` with zero
    // in-flow backdrop wrapper; pressing inside the panel stays open, native `close` dismisses.
    let dlg_open = h.find("confirm-dlg");
    assert!(h.maybe_find("confirm-dlg-backdrop").is_none());
    assert_eq!(
        h.overlay_row(dlg_open),
        Some((
            nativeview_tables::tables::OverlayLayer::Modal,
            String::new(),
            nativeview_tables::tables::OverlayFlags::OPEN
                | nativeview_tables::tables::OverlayFlags::BACKDROP_SCRIM
                | nativeview_tables::tables::OverlayFlags::LIGHT_DISMISS
                | nativeview_tables::tables::OverlayFlags::CLOSE_ON_ESCAPE,
        ))
    );
    assert_eq!(
        h.raw_str(h.find("confirm-dlg-title"), "id"),
        Some("confirm-dlg-title")
    );
    assert_eq!(
        h.raw_str(h.find("confirm-dlg-description"), "id"),
        Some("confirm-dlg-description")
    );
    h.press("confirm-dlg");
    assert!(
        h.maybe_find("confirm-dlg").is_some(),
        "panel press dismissed the dialog"
    );
    h.custom("confirm-dlg", "close", false);
    assert!(h.maybe_find("confirm-dlg").is_none());

    // 3. Popover & Tooltip: ariaExpanded + Escape dismiss.
    assert_eq!(
        h.raw_str(h.find("info-pop-trigger"), "ariaExpanded"),
        Some("false")
    );
    h.press("info-pop-trigger");
    assert_eq!(
        h.raw_str(h.find("info-pop-trigger"), "ariaExpanded"),
        Some("true")
    );
    assert!(h.maybe_find("info-pop-content").is_some());
    h.keydown("info-pop-content", "Escape", false);
    assert!(h.maybe_find("info-pop-content").is_none());

    h.focus("help-tip-trigger");
    assert_eq!(
        h.raw_str(h.find("help-tip-bubble"), "accessibilityRole"),
        Some("tooltip")
    );
    // Tooltips are not expandable widgets: no aria-expanded on the trigger wrapper.
    assert_eq!(h.raw_str(h.find("help-tip-trigger"), "ariaExpanded"), None);
    h.keydown("help-tip-trigger", "Escape", false);
    assert!(h.maybe_find("help-tip-bubble").is_none());

    // 4. DropdownMenu: ArrowDown skips disabled item -> Enter selects & closes.
    h.press("actions-dd-trigger");
    assert_eq!(
        h.raw_str(h.find("actions-dd-menu"), "accessibilityRole"),
        Some("menu")
    );
    assert_eq!(
        h.raw_str(h.find("actions-dd-item-edit"), "accessibilityRole"),
        Some("menuitem")
    );
    assert_eq!(
        h.raw_str(h.find("actions-dd-item-edit"), "tabIndex"),
        Some("0")
    );
    h.keydown("actions-dd-menu", "ArrowDown", false);
    assert_eq!(
        h.raw_str(h.find("actions-dd-item-delete"), "tabIndex"),
        Some("0")
    );
    h.keydown("actions-dd-menu", "Enter", false);
    assert!(h.maybe_find("actions-dd-menu").is_none());
    assert_eq!(h.text_of("overlay-log"), "open-dialog|delete");

    // 5. Toasts: polite + assertive ariaLive, tick auto-expire, manual dismiss.
    h.press("push-info-toast");
    h.press("push-danger-toast");
    assert_eq!(
        h.raw_str(h.find("toasts-item-1"), "accessibilityRole"),
        Some("status")
    );
    assert_eq!(
        h.raw_str(h.find("toasts-item-1"), "ariaLive"),
        Some("polite")
    );
    assert_eq!(
        h.raw_str(h.find("toasts-item-2"), "ariaLive"),
        Some("assertive")
    );

    h.press("tick-toasts");
    assert!(h.maybe_find("toasts-item-1").is_none());
    assert!(h.maybe_find("toasts-item-2").is_some());
    h.press("toasts-dismiss-2");
    assert!(h.maybe_find("toasts-item-2").is_none());
}

#[cfg(feature = "virtual-list")]
fn virtual_list_100k_app(
    ctrl_out: std::rc::Rc<std::cell::Cell<Option<VirtualListController>>>,
) -> impl View {
    let selected = LocalSignal::new(0usize);
    let ctrl = VirtualListController::new(VirtualListControllerConfig {
        item_count: 100_000,
        item_size_estimate: 44.0,
        overscan: OverscanConfig {
            base_px16: Px16::from_px_u32(120),
            trailing_px16: Px16::from_px_u32(120),
            max_leading_px16: Px16::from_px_u32(120),
            lookahead_secs: 0.0,
        },
        ..VirtualListControllerConfig::default()
    });
    ctrl_out.set(Some(ctrl));

    let vl = VirtualList::builder()
        .test_id("vlist")
        .controller(ctrl)
        .get_item_size(Callback::new(|i: usize| 32.0 + ((i % 4) as f32) * 8.0))
        .viewport_override(300.0f32)
        .selected_index(move || Some(selected.get()))
        .aria(AriaConfig::listbox("100k Virtual List"))
        .on_select(move |idx: usize| selected.set(idx))
        .render_item(Callback::new(|idx: usize| AnyView::new(Text(format!("Row #{idx}")))))
        .build();
    let sel_text = Text(move || selected.get().to_string()).test_id("vlist-selected");

    ThemeProvider::builder()
        .theme(Theme::LIGHT)
        .children(AnyView::new(
            Col::builder().children(AnyView::new((vl, sel_text))).build(),
        ))
        .build()
}

#[cfg(feature = "virtual-list")]
#[test]
fn virtual_list_100k_rows_renders_o_viewport_with_scroll_and_keyboard() {
    let ctrl_slot = std::rc::Rc::new(std::cell::Cell::new(None));
    let ctrl_slot_app = std::rc::Rc::clone(&ctrl_slot);
    let mut h = UiHarness::new(move || virtual_list_100k_app(std::rc::Rc::clone(&ctrl_slot_app)));
    let ctrl = ctrl_slot.get().expect("controller");

    assert!(
        h.live_node_count() < 80,
        "100k VirtualList must render O(viewport) nodes, got {}",
        h.live_node_count()
    );
    assert!(h.maybe_find("vlist-item-0").is_some());
    assert!(h.maybe_find("vlist-item-50000").is_none());

    h.scroll("vlist", 2_200_000.0);
    assert!(h.maybe_find("vlist-item-0").is_none());
    assert!(h.maybe_find("vlist-item-50000").is_some());
    assert!(h.live_node_count() < 80);

    let top_h = h
        .backend
        .layout_of(h.find("vlist-leading-spacer"))
        .unwrap()
        .height;
    let bot_h = h
        .backend
        .layout_of(h.find("vlist-trailing-spacer"))
        .unwrap()
        .height;
    assert!(top_h > 2_000_000.0);
    assert!(bot_h > 2_000_000.0);

    h.keydown("vlist", "ArrowDown", false);
    assert_eq!(h.text_of("vlist-selected"), "1");
    h.keydown("vlist", "PageDown", false);
    let after_pgdn: usize = h.text_of("vlist-selected").parse().unwrap();
    assert!(after_pgdn > 1);
    h.keydown("vlist", "ArrowUp", false);
    assert_eq!(
        h.text_of("vlist-selected").parse::<usize>().unwrap(),
        after_pgdn - 1
    );
    h.keydown("vlist", "End", false);
    h.surface.runtime().run(|| ctrl.tick(0));
    h.render();
    assert_eq!(h.text_of("vlist-selected"), "99999");
    assert_eq!(
        h.raw_str(h.find("vlist-item-99999"), "ariaSelected"),
        Some("true")
    );
    h.keydown("vlist", "Home", false);
    h.surface.runtime().run(|| ctrl.tick(0));
    h.render();
    assert_eq!(h.text_of("vlist-selected"), "0");
}

fn wrapped_vertical_separator_app() -> impl View {
    Node::new()
        .test_id("wrap-row")
        .style(
            TypedStyle::row()
                .width_px(100.0)
                .flex_wrap(FlexWrap::Wrap)
                .align(FlexAlign::Center),
        )
        .child(Node::new().style(TypedStyle::new().width_px(80.0).height_px(40.0)))
        .child(
            Separator::builder()
                .test_id("sep-v")
                .orientation(Orientation::Vertical)
                .build(),
        )
        .child(Node::new().style(TypedStyle::new().width_px(80.0).height_px(20.0)))
}

/// A vertical rule spans its own flex line (`align-self: stretch`), never a percentage of the
/// whole wrapping row: that feedback loop inflated the line and overflowed the row.
#[test]
fn vertical_separator_spans_its_flex_line_in_a_wrapping_centered_row() {
    let h = UiHarness::new(wrapped_vertical_separator_app);
    let sep = h
        .backend
        .layout_of(h.find("sep-v"))
        .expect("separator layout");
    let row = h
        .backend
        .layout_of(h.find("wrap-row"))
        .expect("row layout");
    assert_eq!(
        (sep.width, sep.height),
        (1.0, 40.0),
        "separator spans line 1 only: {sep:?}"
    );
    assert_eq!(
        row.height, 60.0,
        "two lines (40 + 20) with no inflated line: {row:?}"
    );
}

#[derive(Clone, PartialEq)]
struct DynTab {
    id: String,
    disabled: bool,
}

#[test]
fn tabs_keyed_reorder_middle_insert_unmount_and_disabled_follow_live_tree() {
    use nativeview_view::{For, Prop};

    let mut h = UiHarness::new(|| {
        let items = LocalSignal::new(vec![
            DynTab { id: "a".into(), disabled: false },
            DynTab { id: "b".into(), disabled: false },
            DynTab { id: "c".into(), disabled: false },
        ]);
        let active = Signal::new("a".to_owned());

        let tabs_for = For::new(
            Prop::Derived(Box::new(move || items.get())),
            |t: &DynTab| t.id.clone(),
            move |row: ReadSignal<DynTab>| {
                let id = row.peek().id;
                let label = id.clone();
                TabTrigger::builder()
                    .value(id)
                    .disabled(move || row.with(|t| t.disabled))
                    .children(nativeview_view::AnyView::new(Text(label)))
                    .build()
            },
        );

        view! {
            ThemeProvider(theme: Theme::DARK) {
                Col {
                    TabsRoot(
                        value: move || Some(active.get()),
                        on_change: move |v: String| active.set(v),
                        id_prefix: "dyn",
                    ) {
                        TabList(test_id: "dyn-tablist") {
                            {tabs_for}
                        }
                    }
                    Text(move || active.get(), test_id: "dyn-active")
                    Button(
                        test_id: "btn-reorder",
                        on_press: move |()| {
                            items.set(vec![
                                DynTab { id: "c".into(), disabled: false },
                                DynTab { id: "a".into(), disabled: false },
                                DynTab { id: "b".into(), disabled: false },
                            ]);
                        },
                    ) { Text("Reorder") }
                    Button(
                        test_id: "btn-insert-middle",
                        on_press: move |()| {
                            items.set(vec![
                                DynTab { id: "c".into(), disabled: false },
                                DynTab { id: "x".into(), disabled: false },
                                DynTab { id: "a".into(), disabled: false },
                                DynTab { id: "b".into(), disabled: false },
                            ]);
                        },
                    ) { Text("InsertMiddle") }
                    Button(
                        test_id: "btn-unmount-and-disable",
                        on_press: move |()| {
                            items.set(vec![
                                DynTab { id: "c".into(), disabled: false },
                                DynTab { id: "a".into(), disabled: false },
                                DynTab { id: "b".into(), disabled: true },
                            ]);
                        },
                    ) { Text("UnmountDisable") }
                }
            }
        }
    });

    // Initial order: [a, b, c], active = a.
    assert_eq!(h.text_of("dyn-active"), "a");
    let a_node_before = h.find("dyn-tab-a");

    // 1. Keyed reorder to [c, a, b] — keyed node moves without remounting!
    h.press("btn-reorder");
    assert_eq!(
        h.find("dyn-tab-a"),
        a_node_before,
        "keyed <For> must move existing TabTrigger node instead of remounting"
    );
    h.keydown("dyn-tab-a", "ArrowLeft", false);
    assert_eq!(h.text_of("dyn-active"), "c", "ArrowLeft from a in [c, a, b] must select c");
    h.keydown("dyn-tab-c", "ArrowRight", false);
    assert_eq!(h.text_of("dyn-active"), "a", "ArrowRight from c in [c, a, b] must select a");
    h.keydown("dyn-tab-a", "End", false);
    assert_eq!(h.text_of("dyn-active"), "b", "End in [c, a, b] must select b");
    h.keydown("dyn-tab-b", "Home", false);
    assert_eq!(h.text_of("dyn-active"), "c", "Home in [c, a, b] must select c");

    // 2. Insert "x" in the middle -> [c, x, a, b].
    h.press("btn-insert-middle");
    h.keydown("dyn-tab-c", "ArrowRight", false);
    assert_eq!(h.text_of("dyn-active"), "x", "ArrowRight from c must hit newly inserted middle tab x");
    h.keydown("dyn-tab-x", "ArrowRight", false);
    assert_eq!(h.text_of("dyn-active"), "a", "ArrowRight from x must hit a");

    // 3. Unmount "x" and dynamically disable "b" -> [c, a, b(disabled)].
    h.press("btn-unmount-and-disable");
    assert!(h.maybe_find("dyn-tab-x").is_none(), "x must be unmounted");
    h.keydown("dyn-tab-a", "ArrowRight", false);
    assert_eq!(
        h.text_of("dyn-active"),
        "c",
        "ArrowRight from a must skip disabled b and wrap to c (never visiting unmounted x)"
    );
    h.keydown("dyn-tab-c", "ArrowLeft", false);
    assert_eq!(
        h.text_of("dyn-active"),
        "a",
        "ArrowLeft from c must skip disabled b and wrap to a"
    );
}

#[test]
fn nested_tabs_navigate_independently() {
    let mut h = UiHarness::new(|| {
        view! {
            ThemeProvider(theme: Theme::DARK) {
                TabsRoot(default_value: "outer1", id_prefix: "outer") {
                    TabList {
                        TabTrigger(value: "outer1") { Text("Outer 1") }
                        TabTrigger(value: "outer2") { Text("Outer 2") }
                    }
                    TabPanel(value: "outer1") {
                        TabsRoot(default_value: "inner1", id_prefix: "inner") {
                            TabList {
                                TabTrigger(value: "inner1") { Text("Inner 1") }
                                TabTrigger(value: "inner2") { Text("Inner 2") }
                            }
                            TabPanel(value: "inner1") { Text("Inner Panel 1") }
                            TabPanel(value: "inner2") { Text("Inner Panel 2") }
                        }
                    }
                    TabPanel(value: "outer2") { Text("Outer Panel 2") }
                }
            }
        }
    });

    h.keydown("inner-tab-inner1", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("inner-tab-inner2"), "ariaSelected"), Some("true"));
    assert_eq!(h.raw_str(h.find("outer-tab-outer1"), "ariaSelected"), Some("true"));

    h.keydown("outer-tab-outer1", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("outer-tab-outer2"), "ariaSelected"), Some("true"));
}

#[test]
fn tabs_stop_tablist_search_at_root_and_respect_visibility_hidden_with_visible_override() {
    use nativeview_tables::tables::{Visibility, Visual};
    use nativeview_view::{table_fn, ModifierList};

    let mut h = UiHarness::new(|| {
        let mut hide_tab = ModifierList::new();
        hide_tab.push(table_fn(|tx, id| {
            tx.edit::<Visual>(id).visibility(Visibility::Hidden);
        }));
        let hide_wrap = table_fn(|tx, id| {
            tx.edit::<Visual>(id).visibility(Visibility::Hidden);
        });
        let mut show_vis = ModifierList::new();
        show_vis.push(table_fn(|tx, id| {
            tx.edit::<Visual>(id).visibility(Visibility::Visible);
        }));
        view! {
            ThemeProvider(theme: Theme::DARK) {
                // Outer TabList wrapping an inner TabsRoot that omits its own TabList:
                // inner upward search must stop at inner `TabsRoot::root_node` and still
                // navigate its own tabs without scanning the outer TabList.
                TabsRoot(default_value: "o1", id_prefix: "o") {
                    TabList {
                        TabTrigger(value: "o1") { Text("O1") }
                        TabsRoot(default_value: "i1", id_prefix: "i") {
                            TabTrigger(value: "i1") { Text("I1") }
                            TabTrigger(value: "i2") { Text("I2") }
                        }
                        TabTrigger(value: "o2") { Text("O2") }
                    }
                }

                // Visibility::Hidden tabs are skipped, while an explicit Visibility::Visible
                // descendant inside a Visibility::Hidden wrapper remains navigable.
                TabsRoot(default_value: "v1", id_prefix: "vis") {
                    TabList {
                        TabTrigger(value: "v1") { Text("V1") }
                        TabTrigger(value: "v2", with: hide_tab) { Text("V2 hidden") }
                        Node(with: hide_wrap) {
                            TabTrigger(value: "v3") { Text("V3 inherited hidden") }
                            TabTrigger(value: "v4", with: show_vis) { Text("V4 visible override") }
                        }
                        TabTrigger(value: "v5") { Text("V5") }
                    }
                }
            }
        }
    });

    // Inner TabsRoot without TabList navigates its own tabs cleanly.
    h.keydown("i-tab-i1", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("i-tab-i2"), "ariaSelected"), Some("true"));
    assert_eq!(h.raw_str(h.find("o-tab-o1"), "ariaSelected"), Some("true"));

    // Visibility::Hidden tabs (v2 direct, v3 inherited) are skipped; v4 (explicit Visible) is kept!
    h.keydown("vis-tab-v1", "ArrowRight", false);
    assert_eq!(
        h.raw_str(h.find("vis-tab-v4"), "ariaSelected"),
        Some("true"),
        "ArrowRight from v1 must skip v2 (hidden) and v3 (inherited hidden) and land on v4 (visible override)"
    );
    h.keydown("vis-tab-v4", "ArrowRight", false);
    assert_eq!(h.raw_str(h.find("vis-tab-v5"), "ariaSelected"), Some("true"));
}
