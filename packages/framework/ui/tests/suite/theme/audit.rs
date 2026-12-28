//! Rendered contract: a showcase of every stateful `nativeview-ui` component, mounted in each polarity,
//! keeps every text run readable (WCAG 1.4.3) and every checked/selected indicator visible
//! (WCAG 1.4.11). Complements the pure role-pairing matrix in `theme_contrast.rs`.

use crate::common;

use std::cell::Cell;

use common::UiHarness;
use nativeview_i18n::{CalendarDate, LocaleId};
use nativeview_ui::audit::{
    forced_colors_boundary_violations, indicator_contrast_violations, text_contrast_violations,
};
use nativeview_ui::prelude::*;
use nativeview_ui::{Polarity, Skin, TabListVariant};
use nativeview_view::{component, view, AnyView, Text, View};

thread_local! {
    static POLARITY: Cell<Polarity> = const { Cell::new(Polarity::Light) };
}

#[component]
fn Showcase() -> impl View {
    let theme = Theme::preset(POLARITY.with(Cell::get), Skin::Precision);
    let toast = use_toast();
    for v in [
        ToastVariant::Info,
        ToastVariant::Success,
        ToastVariant::Warning,
        ToastVariant::Danger,
        ToastVariant::Loading,
    ] {
        toast.push(
            ToastOptions::new(format!("{v:?} toast"))
                .with_description("Details")
                .with_variant(v)
                .with_duration_ms(None),
        );
    }
    let date = CalendarDate::new(2024, 2, 14).ok();
    let locale = LocaleId::parse("en-US").expect("valid locale");
    let faq = vec![
        AccordionItem::new("q1", "Question", "Answer"),
        AccordionItem::new("q2", "Other", "More"),
    ];
    let options = vec![
        ComboboxOption::new("rust", "Rust"),
        ComboboxOption::new("zig", "Zig"),
    ];
    let menu = vec![
        MenuItem::new("edit", "Edit"),
        MenuItem::new("delete", "Delete").destructive(true),
    ];

    let buttons: Vec<AnyView> = [
        ButtonVariant::Primary,
        ButtonVariant::Secondary,
        ButtonVariant::Ghost,
        ButtonVariant::Destructive,
        ButtonVariant::Outline,
    ]
    .into_iter()
    .map(|v| {
        AnyView::new(
            Button::builder()
                .variant(v)
                .children(AnyView::new(Text(format!("{v:?}"))))
                .build(),
        )
    })
    .collect();

    let badges: Vec<AnyView> = [
        BadgeVariant::Neutral,
        BadgeVariant::Accent,
        BadgeVariant::Success,
        BadgeVariant::Warning,
        BadgeVariant::Danger,
        BadgeVariant::Hairline,
        BadgeVariant::Glass,
    ]
    .into_iter()
    .flat_map(|v| {
        [
            AnyView::new(
                Badge::builder()
                    .label(format!("{v:?}"))
                    .variant(v)
                    .build(),
            ),
            AnyView::new(
                Badge::builder()
                    .label(format!("{v:?} subtle"))
                    .variant(v)
                    .subtle(true)
                    .build(),
            ),
        ]
    })
    .collect();

    view! {
        ThemeProvider(theme: theme) {
            Col(
                padding: 12.0,
                gap: 8.0,
                nv_style: TypedStyle::new().bg(theme.surface.canvas).color(theme.text.primary),
            ) {
                Row {
                    {buttons}
                    IconButton(accessibility_label: "Close", icon: "x")
                }
                Row {
                    {badges}
                }
                Row {
                    Checkbox(label: "Checked", checked: CheckboxState::Checked)
                    Checkbox(label: "Mixed", checked: CheckboxState::Indeterminate)
                    Checkbox(label: "Off")
                    Switch(label: "On", checked: true)
                    Switch(label: "Off")
                }
                TabsRoot(default_value: "a") {
                    TabList {
                        TabTrigger(value: "a") { "Selected" }
                        TabTrigger(value: "b") { "Other" }
                    }
                    TabPanel(value: "a", children: ChildrenFn::new(|| Text("Panel")))
                }
                TabsRoot(default_value: "a", has_panels: false) {
                    TabList(variant: TabListVariant::FloatingPill) {
                        TabTrigger(value: "a") { "Pill selected" }
                        TabTrigger(value: "b") { "Pill other" }
                    }
                }
                Input(value: "ada", label: "Email", helper_text: "Work address", error: "Invalid email")
                Input(value: "", label: "Notes", multiline: true)
                Combobox(label: "Languages", options: options, multi: true, test_id: "fc-cb")
                Card(variant: CardVariant::Elevated) {
                    "Card body"
                    Separator(orientation: nativeview_ui::Orientation::Horizontal)
                }
                Accordion(items: faq, default_open_id: "q1")
                Disclosure(summary: "More", default_open: true) { "Disclosed" }
                DatePicker(label: "Date", locale: locale, value: date, today: date, open: true)
                DropdownMenu(open: true, trigger_label: "Menu", items: menu)
                Tooltip(content: "Hint", open: true) {
                    Button { "Hover" }
                }
            }
        }
    }
}

#[component]
fn Root() -> impl View {
    view! { ToastProvider { Showcase() } }
}

#[test]
fn every_component_state_is_readable_and_visible_in_every_polarity() {
    let mut violations = Vec::new();
    let mut runs = 0;
    let mut indicators = 0;
    for p in Polarity::ALL {
        POLARITY.with(|c| c.set(p));
        let h = UiHarness::new(|| Root::builder().build());
        let store = h.surface.store();
        let theme = Theme::preset(p, Skin::Precision);
        let text_min = if theme.is_high_contrast() { 7.0 } else { 4.5 };
        runs += store
            .live_nodes()
            .filter(|&id| {
                store
                    .try_row::<nativeview_tables::tables::TextContent>(id)
                    .is_some()
            })
            .count();
        indicators += store
            .live_nodes()
            .filter(|&id| {
                store
                    .try_row::<nativeview_tables::tables::Accessibility>(id)
                    .is_some_and(|a| {
                        use nativeview_tables::tables::AriaTriState::{Mixed, True};
                        matches!(a.checked(), Some(True | Mixed)) || a.selected() == Some(True)
                    })
            })
            .count();
        for v in text_contrast_violations(store, text_min) {
            violations.push(format!(
                "{p:?} text {:?} {:.2}:1 ({:?} on {:?})",
                v.text, v.ratio, v.fg, v.bg
            ));
        }
        for v in indicator_contrast_violations(store, theme.non_text_min()) {
            violations.push(format!(
                "{p:?} {} indicator #{} {:.2}:1 ({:?} on {:?})",
                v.text,
                v.node.raw(),
                v.ratio,
                v.fg,
                v.bg
            ));
        }
    }
    assert!(
        runs > 200,
        "showcase must mount its components, saw {runs} text runs"
    );
    assert!(
        indicators >= 4 * 5,
        "checked/selected states must reach the store, saw {indicators}"
    );
    assert!(
        violations.is_empty(),
        "{} violations:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// Forced Colors repaints only reserved borders, so every interactive / container role in the
/// showcase (buttons, icon buttons, open menu + menuitems, open combobox listbox + options, tabs,
/// dialog, tooltip) must reserve one in every polarity.
#[test]
fn every_interactive_role_reserves_a_forced_colors_border_in_every_polarity() {
    let mut violations = Vec::new();
    let mut checked = 0usize;
    for p in Polarity::ALL {
        POLARITY.with(|c| c.set(p));
        let mut h = UiHarness::new(|| Root::builder().build());
        h.keydown("fc-cb-input", "ArrowDown", false);
        let store = h.surface.store();
        for role in ["menuitem", "option", "listbox", "menu"] {
            assert!(
                store
                    .live_nodes()
                    .any(|id| h.raw_str(id, "accessibilityRole") == Some(role)),
                "{p:?}: showcase must mount an open `{role}`"
            );
        }
        checked += store
            .live_nodes()
            .filter(|&id| h.raw_str(id, "accessibilityRole").is_some())
            .count();
        for (id, role) in forced_colors_boundary_violations(store) {
            let tid = h.raw_str(id, "testID").unwrap_or("");
            violations.push(format!("{p:?} role={role} #{} test_id={tid:?}", id.raw()));
        }
    }
    assert!(
        checked > 40,
        "showcase must mount role nodes, saw {checked}"
    );
    assert!(
        violations.is_empty(),
        "{} roles without a reserved border:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

mod indicator_masking {
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_tables::tables::{Accessibility, AriaTriState, Display, Layout, Visual};
    use nativeview_ui::audit::indicator_contrast_violations;

    const PAGE: Rgba = Rgba::rgb(255, 255, 255);
    const FAINT: Rgba = Rgba::rgb(250, 250, 250);
    const INK: Rgba = Rgba::rgb(0, 0, 0);

    #[derive(Clone, Copy)]
    enum State {
        Checked,
        Selected,
        Pressed,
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
            State::Checked => {
                tx.edit::<Accessibility>(ctl).checked(Some(AriaTriState::True));
            }
            State::Selected => {
                tx.edit::<Accessibility>(ctl).selected(Some(AriaTriState::True));
            }
            State::Pressed => {
                tx.edit::<Accessibility>(ctl).pressed(Some(AriaTriState::True));
            }
        }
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

    fn violating(store: &NodeStore) -> Vec<NodeId> {
        indicator_contrast_violations(store, 3.0).iter().map(|v| v.node).collect()
    }

    #[test]
    fn an_invisible_switch_track_fails_even_with_a_high_contrast_thumb() {
        let (store, ctl) = control(State::Checked, None, &[(Some(FAINT), false, Some(INK))]);
        assert_eq!(violating(&store), [ctl], "track judged, thumb ignored");
        let (store, _) = control(State::Checked, None, &[(Some(INK), false, Some(PAGE))]);
        assert!(violating(&store).is_empty(), "a visible track passes");
    }

    #[test]
    fn a_borderless_nav_tab_fails_even_with_a_high_contrast_badge() {
        let (store, ctl) = control(State::Selected, Some(FAINT), &[(Some(INK), false, None)]);
        assert_eq!(violating(&store), [ctl], "tab judged by its own fill");
    }

    #[test]
    fn pressed_toggles_are_audited() {
        let (store, ctl) = control(State::Pressed, Some(FAINT), &[]);
        assert_eq!(violating(&store), [ctl], "a faint pressed toggle fails");
        let (store, _) = control(State::Pressed, Some(INK), &[]);
        assert!(violating(&store).is_empty(), "an inked pressed toggle passes");
    }

    #[test]
    fn hidden_descendants_never_stand_in_for_the_indicator() {
        let (store, ctl) = control(State::Checked, None, &[(Some(INK), true, None), (Some(FAINT), false, None)]);
        assert_eq!(violating(&store), [ctl], "display:none box skipped");
        let (store, ctl) = control(State::Checked, None, &[]);
        assert_eq!(violating(&store), [ctl], "painting nothing fails at 1:1");
    }
}

/// `Left` and `Right` stay where they are in right-to-left languages; `Start` and `End` follow.
#[test]
fn no_component_pins_its_text_to_one_side() {
    use nativeview_tables::tables::{TextAlign, TextContent, Typography};

    let h = UiHarness::new(|| Root::builder().build());
    let store = h.surface.store();
    let pinned: Vec<String> = store
        .live_nodes()
        .filter(|&id| {
            store
                .try_row::<Typography>(id)
                .is_some_and(|t| matches!(t.text_align(), TextAlign::Left | TextAlign::Right))
        })
        .map(|id| {
            let text = store.try_row::<TextContent>(id).map(|t| t.text().to_owned());
            format!("#{} {text:?}", id.raw())
        })
        .collect();
    assert!(pinned.is_empty(), "text pinned to one side:\n{}", pinned.join("\n"));
}
