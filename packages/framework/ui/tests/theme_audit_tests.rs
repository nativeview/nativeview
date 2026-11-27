//! Rendered contract: a showcase of every stateful `nve-ui` component, mounted in each polarity,
//! keeps every text run readable (WCAG 1.4.3) and every checked/selected indicator visible
//! (WCAG 1.4.11). Complements the pure role-pairing matrix in `theme_contrast_tests.rs`.

mod common;

use std::cell::Cell;

use common::UiHarness;
use nve_dioxus::prelude::*;
use nve_i18n::{CalendarDate, LocaleId};
use nve_ui::audit::{indicator_contrast_violations, text_contrast_violations};
use nve_ui::prelude::*;
use nve_ui::{AppBrand, ColorHex, Polarity};

thread_local! {
    static POLARITY: Cell<Polarity> = const { Cell::new(Polarity::Light) };
}

#[component]
fn Showcase() -> Element {
    let theme = Theme::preset(POLARITY.with(Cell::get), AppBrand::Default);
    let mut toast = use_toast();
    use_hook(|| {
        for v in [ToastVariant::Info, ToastVariant::Success, ToastVariant::Warning, ToastVariant::Danger] {
            toast.push(ToastOptions::new(format!("{v:?} toast")).with_description("Details").with_variant(v).with_duration_ms(None));
        }
    });
    let date = CalendarDate::new(2024, 2, 14).ok();
    let Ok(locale) = LocaleId::parse("en-US") else { return rsx! {} };
    let faq = vec![AccordionItem::new("q1", "Question", "Answer"), AccordionItem::new("q2", "Other", "More")];
    let options = vec![ComboboxOption::new("rust", "Rust"), ComboboxOption::new("zig", "Zig")];
    let menu = vec![MenuItem::new("edit", "Edit"), MenuItem::new("delete", "Delete").destructive(true)];

    rsx! {
        ThemeProvider {
            theme,
            Col {
                padding: 12.0,
                gap: 8.0,
                style: format!("background-color: {}; color: {};", theme.surface.canvas.hex(), theme.text.primary.hex()),
                Row {
                    for v in [ButtonVariant::Primary, ButtonVariant::Secondary, ButtonVariant::Ghost, ButtonVariant::Destructive, ButtonVariant::Outline] {
                        Button { variant: v, "{v:?}" }
                    }
                    IconButton { accessibility_label: "Close".to_string(), icon: "x".to_string() }
                }
                Row {
                    for v in [BadgeVariant::Neutral, BadgeVariant::Accent, BadgeVariant::Success, BadgeVariant::Warning, BadgeVariant::Danger] {
                        Badge { label: format!("{v:?}"), variant: v }
                    }
                }
                Row {
                    Checkbox { label: "Checked", checked: true }
                    Checkbox { label: "Mixed", indeterminate: true }
                    Checkbox { label: "Off" }
                    Switch { label: "On", checked: true }
                    Switch { label: "Off" }
                }
                TabsRoot {
                    default_value: "a",
                    TabList {
                        TabTrigger { value: "a", "Selected" }
                        TabTrigger { value: "b", "Other" }
                    }
                    TabPanel { value: "a", text { "Panel" } }
                }
                Input { value: "ada".to_string(), label: "Email", helper_text: "Work address", error: Some("Invalid email".into()) }
                Input { value: String::new(), label: "Notes", multiline: true }
                Combobox { label: "Languages", options, multi: true }
                Card {
                    variant: CardVariant::Elevated,
                    text { "Card body" }
                    Separator { orientation: nve_ui::Orientation::Horizontal }
                }
                Accordion { items: faq, default_open_id: Some("q1".into()) }
                Disclosure { summary: "More", default_open: true, text { "Disclosed" } }
                DatePicker { label: "Date", locale, value: date, today: date, open: Some(true) }
                DropdownMenu { open: true, trigger_label: "Menu".to_string(), items: menu }
                Tooltip { content: "Hint".to_string(), open: Some(true), Button { "Hover" } }
            }
        }
    }
}

#[component]
fn Root() -> Element {
    rsx! { ToastProvider { Showcase {} } }
}

#[test]
fn every_component_state_is_readable_and_visible_in_every_polarity() {
    let mut violations = Vec::new();
    let mut runs = 0;
    let mut indicators = 0;
    for p in Polarity::ALL {
        POLARITY.with(|c| c.set(p));
        let h = UiHarness::new(Root);
        let store = h.surface.store();
        let theme = Theme::preset(p, AppBrand::Default);
        let text_min = if theme.is_high_contrast() { 7.0 } else { 4.5 };
        runs += store.live_nodes().filter(|&id| store.try_row::<nve_components::tables::TextContent>(id).is_some()).count();
        indicators += store
            .live_nodes()
            .filter(|&id| {
                store.try_row::<nve_components::tables::Accessibility>(id).is_some_and(|a| {
                    use nve_components::tables::AriaTriState::{Mixed, True};
                    matches!(a.checked(), True | Mixed) || a.selected() == True
                })
            })
            .count();
        for v in text_contrast_violations(store, text_min) {
            violations.push(format!("{p:?} text {:?} {:.2}:1 ({:?} on {:?})", v.text, v.ratio, v.fg, v.bg));
        }
        for v in indicator_contrast_violations(store, theme.non_text_min()) {
            violations.push(format!("{p:?} {} indicator #{} {:.2}:1 ({:?} on {:?})", v.text, v.node.raw(), v.ratio, v.fg, v.bg));
        }
    }
    assert!(runs > 200, "showcase must mount its components, saw {runs} text runs");
    assert!(indicators >= 4 * 5, "checked/selected states must reach the store, saw {indicators}");
    assert!(violations.is_empty(), "{} violations:\n{}", violations.len(), violations.join("\n"));
}

mod indicator_masking {
    use nve_components::tables::{Accessibility, AriaTriState, Display, Layout, Visual};
    use nve_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nve_ui::audit::indicator_contrast_violations;

    const PAGE: Rgba = Rgba::rgb(255, 255, 255);
    const FAINT: Rgba = Rgba::rgb(250, 250, 250);
    const INK: Rgba = Rgba::rgb(0, 0, 0);

    #[derive(Clone, Copy)]
    enum State {
        Checked,
        Selected,
    }

    /// `page > control(state, own fill) > [(fill, display:none, painted child)…]`; `None` fills
    /// are transparent. Returns the store and the control.
    fn control(state: State, own: Option<Rgba>, kids: &[(Option<Rgba>, bool, Option<Rgba>)]) -> (NodeStore, NodeId) {
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        let page = tx.create();
        tx.edit::<Visual>(page).background(PAGE);
        let ctl = tx.create();
        match state {
            State::Checked => tx.edit::<Accessibility>(ctl).checked(AriaTriState::True),
            State::Selected => tx.edit::<Accessibility>(ctl).selected(AriaTriState::True),
        };
        if let Some(fill) = own {
            tx.edit::<Visual>(ctl).background(fill);
        }
        let mut children = Vec::new();
        for &(fill, hidden, grandchild) in kids {
            let kid = tx.create();
            if let Some(fill) = fill {
                tx.edit::<Visual>(kid).background(fill);
            }
            if hidden {
                tx.edit::<Layout>(kid).display(Display::None);
            }
            if let Some(g) = grandchild {
                let thumb = tx.create();
                tx.edit::<Visual>(thumb).background(g);
                tx.set_children(kid, &[thumb]);
            }
            children.push(kid);
        }
        tx.set_children(ctl, &children);
        tx.set_children(page, &[ctl]);
        tx.set_children(NodeId::ROOT, &[page]);
        tx.commit_into(&mut changes);
        (store, ctl)
    }

    #[test]
    fn an_invisible_switch_track_fails_even_with_a_high_contrast_thumb() {
        let (store, ctl) = control(State::Checked, None, &[(Some(FAINT), false, Some(INK))]);
        let v = indicator_contrast_violations(&store, 3.0);
        assert_eq!(v.iter().map(|v| v.node).collect::<Vec<_>>(), [ctl], "track judged, thumb ignored: {v:?}");
        let (store, _) = control(State::Checked, None, &[(Some(INK), false, Some(PAGE))]);
        assert!(indicator_contrast_violations(&store, 3.0).is_empty(), "a visible track passes");
    }

    #[test]
    fn a_borderless_nav_tab_fails_even_with_a_high_contrast_badge() {
        let (store, ctl) = control(State::Selected, Some(FAINT), &[(Some(INK), false, None)]);
        let v = indicator_contrast_violations(&store, 3.0);
        assert_eq!(v.iter().map(|v| v.node).collect::<Vec<_>>(), [ctl], "tab judged by its own fill: {v:?}");
    }

    #[test]
    fn hidden_descendants_never_stand_in_for_the_indicator() {
        let (store, ctl) = control(State::Checked, None, &[(Some(INK), true, None), (Some(FAINT), false, None)]);
        let v = indicator_contrast_violations(&store, 3.0);
        assert_eq!(v.iter().map(|v| v.node).collect::<Vec<_>>(), [ctl], "display:none box skipped: {v:?}");
        let (store, ctl) = control(State::Checked, None, &[]);
        assert_eq!(indicator_contrast_violations(&store, 3.0)[0].node, ctl, "painting nothing fails at 1:1");
    }
}
