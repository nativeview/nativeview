//! Dialogs, menus and panels take the focus as a whole. A ring around all of that says nothing to people, and every
//! host would draw its own.

use nativeview_abi::ColorRgba;
use nativeview_engine::is_focusable_self;
use nativeview_store::NodeId;
use nativeview_tables::StylePatchExt;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{Accessibility, AriaRole, Interaction, Responsive, Visual};
use nativeview_ui::prelude::*;
use nativeview_view::{AnyView, IntoAnyView, Node, Text, view};

use crate::common::UiHarness;

/// The ring that each container with the focus shows. `None`: the host decides.
fn rings(h: &UiHarness) -> Vec<Option<f32>> {
    let store = h.surface.store();
    let is_whole = |&id: &NodeId| {
        is_focusable_self(store, id)
            && store.try_row::<Interaction>(id).and_then(|i| i.tab_index()) == Some(-1)
            && matches!(
                store.try_row::<Accessibility>(id).and_then(|a| a.role()),
                Some(AriaRole::Dialog | AriaRole::AlertDialog | AriaRole::Menu)
            )
    };
    let ring = |id: NodeId| {
        let rules = store.resource::<StyleRules>(store.try_row::<Responsive>(id)?.style_rules())?;
        let with_keys = |mask| mask == Some(InteractionState::FOCUS_VISIBLE);
        rules.iter().find(|rule| with_keys(rule.predicate.only_self_states()))?.patch.get_prop(Visual::OUTLINE_WIDTH)
    };
    store.live_nodes().filter(is_whole).map(ring).collect()
}

fn mounted(app: impl Fn() -> AnyView + 'static) -> UiHarness {
    UiHarness::new(move || {
        let app = app();
        view! { ThemeProvider(theme: Theme::LIGHT) { {app} } }
    })
}

#[test]
fn nothing_that_takes_the_focus_as_a_whole_has_a_ring() {
    type App = fn() -> AnyView;
    let cases: [(&str, App); 6] = [
        ("dialog", || view! { Dialog(open: true, title: "Rename") { "body" } }.into_any_view()),
        ("alert", || view! { AlertDialog(open: true, title: "Delete?") }.into_any_view()),
        ("sheet", || view! { Sheet(open: true, title: "Filter") { "body" } }.into_any_view()),
        ("popover", || view! { Popover(open: true, trigger_label: "More") { "body" } }.into_any_view()),
        ("hover card", || {
            let trigger = Node::new().child(Text("who")).into_any_view();
            view! { HoverCard(open: true, trigger: trigger) { "body" } }.into_any_view()
        }),
        ("menu", || {
            let items = vec![MenuItem::new("copy", "Copy"), MenuItem::new("paste", "Paste")];
            DropdownMenu::builder().open(true).trigger_label("Actions").items(items).build().into_any_view()
        }),
    ];
    for (name, app) in cases {
        assert_eq!(rings(&mounted(app)), [Some(0.0)], "{name}");
    }
}

#[test]
fn an_app_can_still_ask_for_a_ring_around_its_dialog() {
    let h = mounted(|| {
        let ring = TypedStyle::new().on_focus_visible_with(|p| p.outline(3.0, ColorRgba::rgb(37, 99, 235)));
        view! { AlertDialog(open: true, title: "Delete?", nv_style: ring) }.into_any_view()
    });
    assert_eq!(rings(&h), [Some(3.0)]);
}
