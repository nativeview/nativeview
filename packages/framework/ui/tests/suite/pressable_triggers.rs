//! End-to-end tests for styled interactive triggers migrated onto [`Pressable`] (`nv.pressable`):
//! `Checkbox`, `Switch`, `RadioGroup` options, `TabTrigger`, `DropdownMenu` trigger/items, and
//! `ContextMenu` fallback items — verifying WAI-ARIA keyboard contracts, tooltip merging, haptics,
//! and Web SSR + live commit parity across `web-html-web`, `button-web`, and `toggle-web`.

use std::cell::Cell;
use std::rc::Rc;

use crate::common::UiHarness;
use nativeview_abi::{EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs};
use nativeview_backend_web::WebBackend;
use nativeview_button::Pressable as PressableTable;
use nativeview_haptics::Haptic;
use nativeview_reactive::LocalSignal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRole, AriaTriState, Interaction};
use nativeview_toggle::Toggle as ToggleTable;
#[cfg(feature = "overlays")]
use nativeview_ui::{ContextMenu, DropdownMenu, MenuItem, Tooltip};
use nativeview_ui::{
    Checkbox, CheckboxState, ListOption, PressActivationKeys, Pressable, RadioGroup, Switch,
    TabList, TabPanel, TabTrigger, TabsRoot, Theme, ThemeProvider, ToggleAction,
};
use nativeview_view::{AnyView, Node, ReactiveSurface, Text};

#[test]
fn migrated_triggers_emit_pressable_enforce_wai_aria_keys_and_render_button_web_ssr() {
    let cb_hits = Rc::new(Cell::new(0u32));
    let sw_hits = Rc::new(Cell::new(0u32));
    let rg_hits = Rc::new(Cell::new(0u32));
    let tab_hits = Rc::new(Cell::new(0u32));
    let dd_hits = Rc::new(Cell::new(0u32));
    let press_space_hits = Rc::new(Cell::new(0u32));

    let cb_in = Rc::clone(&cb_hits);
    let sw_in = Rc::clone(&sw_hits);
    let rg_in = Rc::clone(&rg_hits);
    let tab_in = Rc::clone(&tab_hits);
    let dd_in = Rc::clone(&dd_hits);
    let ps_in = Rc::clone(&press_space_hits);

    let mut h = UiHarness::new(move || {
        let cb_state = LocalSignal::new(CheckboxState::Unchecked);
        let sw_state = LocalSignal::new(false);
        let rg_state = LocalSignal::new(Option::<String>::Some("a".into()));
        let tab_state = LocalSignal::new(String::from("one"));
        let dd_open = LocalSignal::new(true);

        let cb_c = Rc::clone(&cb_in);
        let sw_c = Rc::clone(&sw_in);
        let rg_c = Rc::clone(&rg_in);
        let tab_c = Rc::clone(&tab_in);
        let dd_c = Rc::clone(&dd_in);
        let ps_c = Rc::clone(&ps_in);

        let cb = Checkbox::builder()
            .test_id("mig-cb")
            .checked(cb_state)
            .label("Accept terms")
            .on_change(move |next: bool| {
                cb_c.set(cb_c.get() + 1);
                cb_state.set(CheckboxState::from(next));
            })
            .build();

        let sw = Switch::builder()
            .test_id("mig-sw")
            .checked(sw_state)
            .label("Dark mode")
            .on_change(move |next: bool| {
                sw_c.set(sw_c.get() + 1);
                sw_state.set(next);
            })
            .action(ToggleAction::on_invoke(move |_next: bool| {}))
            .build();

        #[cfg(feature = "overlays")]
        let cb_wrapped = Tooltip::builder()
            .content("Checkbox hint")
            .open(true)
            .test_id("mig-cb-tip")
            .children(AnyView::new(cb))
            .build();
        #[cfg(not(feature = "overlays"))]
        let cb_wrapped = cb;

        #[cfg(feature = "overlays")]
        let sw_wrapped = Tooltip::builder()
            .content("Switch hint")
            .open(true)
            .test_id("mig-sw-tip")
            .children(AnyView::new(sw))
            .build();
        #[cfg(not(feature = "overlays"))]
        let sw_wrapped = sw;

        let rg = RadioGroup::builder()
            .test_id("mig-rg")
            .options(vec![ListOption::new("a", "Alpha"), ListOption::new("b", "Beta")])
            .value(move || rg_state.get())
            .on_change(move |v: String| {
                rg_c.set(rg_c.get() + 1);
                rg_state.set(Some(v));
            })
            .build();

        let tabs = TabsRoot::builder()
            .id_prefix("mig-tabs")
            .value(move || Some(tab_state.get()))
            .on_change(move |v: String| {
                tab_c.set(tab_c.get() + 1);
                tab_state.set(v);
            })
            .children(AnyView::new((
                TabList::builder()
                    .children(AnyView::new((
                        TabTrigger::builder()
                            .value("one")
                            .children(AnyView::new(Text("One")))
                            .build(),
                        TabTrigger::builder()
                            .value("two")
                            .children(AnyView::new(Text("Two")))
                            .build(),
                    )))
                    .build(),
                TabPanel::builder()
                    .value("one")
                    .children(nativeview_view::ChildrenFn::new(|| Text("P1")))
                    .build(),
                TabPanel::builder()
                    .value("two")
                    .children(nativeview_view::ChildrenFn::new(|| Text("P2")))
                    .build(),
            )))
            .build();

        let space_only = Pressable::builder()
            .test_id("mig-space-only")
            .aria_pressed(AriaTriState::True)
            .keep_focus_on_press(true)
            .activation_keys(PressActivationKeys::SpaceOnly)
            .on_press(move |()| ps_c.set(ps_c.get() + 1))
            .children(AnyView::new(Text("Space only")))
            .build();

        #[cfg(feature = "overlays")]
        let overlays = {
            let dd = DropdownMenu::builder()
                .test_id("mig-dd")
                .open(dd_open)
                .keep_mounted(true)
                .trigger_label("Menu")
                .items(vec![
                    MenuItem::new("copy", "Copy"),
                    MenuItem::new("paste", "Paste"),
                ])
                .on_open_change(move |v: bool| dd_open.set(v))
                .on_select(move |_: String| dd_c.set(dd_c.get() + 1))
                .build();
            let cm = ContextMenu::builder()
                .test_id("mig-cm")
                .items(vec![MenuItem::new("open", "Open")])
                .children(AnyView::new(Text("Right click")))
                .build();
            AnyView::new((dd, cm))
        };
        #[cfg(not(feature = "overlays"))]
        let overlays = {
            let _ = (dd_open, dd_c);
            AnyView::new(Node::new())
        };

        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((cb_wrapped, sw_wrapped, rg, tabs, space_only, overlays)))
            .build()
    });

    let cb_id = h.find("mig-cb");
    let sw_id = h.find("mig-sw");
    let rg_a = h.find("mig-rg-a");
    let tab_one = h.find("mig-tabs-tab-one");
    let space_id = h.find("mig-space-only");

    // 1. Every migrated trigger emits `nv.pressable` and preserves its ARIA role & tooltip wiring.
    {
        let store = h.surface.store();
        for (label, id, expected_role) in [
            ("Checkbox", cb_id, AriaRole::Checkbox),
            ("Switch", sw_id, AriaRole::Switch),
            ("Radio", rg_a, AriaRole::Radio),
            ("TabTrigger", tab_one, AriaRole::Tab),
        ] {
            assert!(store.has::<PressableTable>(id), "{label} must emit nv.pressable");
            assert_eq!(
                store.try_row::<Accessibility>(id).and_then(|a| a.role()),
                Some(expected_role),
                "{label} must preserve AriaRole"
            );
        }
        assert!(store.has::<ToggleTable>(sw_id), "Switch keeps nv.toggle");
        assert!(store.has::<Haptic>(sw_id), "Switch keeps toggle haptics");
        assert!(
            store
                .try_row::<Interaction>(space_id)
                .is_some_and(|i| i.keep_focus_on_press()),
            "keep_focus_on_press forwarded onto Interaction"
        );
        assert_eq!(
            store.try_row::<Accessibility>(space_id).and_then(|a| a.pressed()),
            Some(AriaTriState::True),
            "aria_pressed forwarded onto Accessibility"
        );
        #[cfg(feature = "overlays")]
        {
            assert_eq!(h.raw_str(cb_id, "ariaDescribedBy"), Some("mig-cb-tip-bubble"));
            assert_eq!(h.raw_str(sw_id, "ariaDescribedBy"), Some("mig-sw-tip-bubble"));
            let dd_item = h.find("mig-dd-item-copy");
            assert!(store.has::<PressableTable>(dd_item), "DropdownMenu item must emit nv.pressable");
            assert_eq!(
                store.try_row::<Accessibility>(dd_item).and_then(|a| a.role()),
                Some(AriaRole::MenuItem)
            );
        }
    }

    // 2. WAI-ARIA keyboard contracts:
    // Checkbox: Space toggles; Enter, repeat Space, and Shift+Space NEVER toggle.
    h.keydown("mig-cb", "Enter", false);
    assert_eq!(cb_hits.get(), 0, "Checkbox must NOT toggle on Enter");
    h.keydown("mig-cb", " ", false);
    assert_eq!(cb_hits.get(), 1, "Checkbox must toggle on Space");
    let mut ignored = EventBatchBuf::new();
    ignored.push_key_down(
        SurfaceId::ROOT,
        cb_id,
        TimestampUs(10_000),
        " ",
        "",
        EventFlags::MOD_REPEAT,
        0,
    );
    ignored.push_key_down(
        SurfaceId::ROOT,
        cb_id,
        TimestampUs(10_001),
        " ",
        "",
        EventFlags::MOD_SHIFT,
        0,
    );
    let _ = h.dispatch_events(ignored.as_validated());
    assert_eq!(cb_hits.get(), 1, "repeat and Shift+Space must not toggle Checkbox");

    // Switch: Space AND Enter toggle; repeat keys ignored.
    h.keydown("mig-sw", " ", false);
    h.keydown("mig-sw", "Enter", false);
    assert_eq!(sw_hits.get(), 2, "Switch must toggle on both Space and Enter");
    let mut sw_rep = EventBatchBuf::new();
    sw_rep.push_key_down(
        SurfaceId::ROOT,
        sw_id,
        TimestampUs(10_002),
        "Enter",
        "",
        EventFlags::MOD_REPEAT,
        0,
    );
    let _ = h.dispatch_events(sw_rep.as_validated());
    assert_eq!(sw_hits.get(), 2, "repeat Enter must not toggle Switch");

    // RadioGroup option: Enter never selects; ArrowDown navigates once; Space selects once.
    h.keydown("mig-rg-a", "Enter", false);
    assert_eq!(rg_hits.get(), 0, "Radio option must NOT select on Enter");
    h.keydown("mig-rg-a", "ArrowDown", false);
    assert_eq!(rg_hits.get(), 1, "Radio ArrowDown navigates once");
    h.keydown("mig-rg-b", " ", false);
    assert_eq!(rg_hits.get(), 2, "Radio Space selects once");

    // TabTrigger: ArrowRight navigates once, Enter selects once without double-firing.
    h.keydown("mig-tabs-tab-one", "ArrowRight", false);
    assert_eq!(tab_hits.get(), 1, "TabTrigger ArrowRight switches once");
    h.keydown("mig-tabs-tab-one", "Enter", false);
    assert_eq!(tab_hits.get(), 2, "TabTrigger Enter selects once without double-firing");

    // Direct Pressable with SpaceOnly: Enter ignored, Space fires once.
    h.keydown("mig-space-only", "Enter", false);
    assert_eq!(press_space_hits.get(), 0);
    h.keydown("mig-space-only", " ", false);
    assert_eq!(press_space_hits.get(), 1);

    // DropdownMenu item: ArrowDown advances once, Enter selects once (no double-firing).
    #[cfg(feature = "overlays")]
    {
        h.keydown("mig-dd-item-copy", "ArrowDown", false);
        h.keydown("mig-dd-item-paste", "Enter", false);
        assert_eq!(dd_hits.get(), 1, "DropdownMenu item Enter must select once");
    }

    // 3. Web SSR check with ALL web table systems registered (web-html + button + toggle).
    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    nativeview_toggle_web::register(web.table_registry_mut());
    let ssr = web.render_ssr(h.surface.store());
    for role in ["checkbox", "switch", "radio", "tab"] {
        assert!(
            ssr.html.contains(&format!("role=\"{role}\"")),
            "missing role={role} in SSR: {}",
            ssr.html
        );
    }
    #[cfg(feature = "overlays")]
    assert!(ssr.html.contains("role=\"menuitem\""), "{}", ssr.html);
    assert!(
        ssr.html.matches("data-nv-pressable=\"\"").count() >= 6,
        "expected >= 6 pressable buttons in SSR: {}",
        ssr.html
    );
}

#[test]
fn switch_web_live_commit_preserves_button_type_and_disabled_across_toggle_and_pressable() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let checked = LocalSignal::new(false);
        let disabled = LocalSignal::new(false);
        let sw = Switch::builder()
            .test_id("live-sw")
            .checked(checked)
            .disabled(disabled)
            .label("Sync")
            .on_change(move |v: bool| checked.set(v))
            .build();
        let dis_btn = Node::new()
            .test_id("live-sw-dis")
            .on_press(move |_| disabled.set(true));
        ThemeProvider::builder()
            .theme(Theme::LIGHT)
            .children(AnyView::new((sw, dis_btn)))
            .build()
    });

    let mut web = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(web.table_registry_mut());
    nativeview_button_web::register(web.table_registry_mut());
    nativeview_toggle_web::register(web.table_registry_mut());
    surface.commit_to(FrameId(1), &mut web).expect("frame 1");

    let sw_id = surface.store().find_by_test_id("live-sw").expect("live-sw");
    let dis_id = surface.store().find_by_test_id("live-sw-dis").expect("live-sw-dis");

    assert!(
        web.renderer()
            .plugin_attrs(sw_id)
            .iter()
            .any(|(k, v)| k == "type" && v == "button"),
        "Switch <button> must carry type=button after mount: {:?}",
        web.renderer().plugin_attrs(sw_id)
    );

    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, dis_id, TimestampUs(1_000), 0.0, 0.0);
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut web).expect("frame 2");

    assert!(
        web.renderer()
            .plugin_attrs(sw_id)
            .iter()
            .any(|(k, v)| k == "type" && v == "button"),
        "ToggleWebSystem must not strip type=button on disabled commit: {:?}",
        web.renderer().plugin_attrs(sw_id)
    );
    assert!(
        surface
            .store()
            .try_row::<Interaction>(sw_id)
            .is_some_and(|i| i.disabled()),
        "Switch Interaction::disabled must be true"
    );
}
