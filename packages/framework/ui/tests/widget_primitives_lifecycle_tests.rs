//! Lifecycle, detachment, `NodeId` stability, degenerate numeric, form-draft, and adaptive-style
//! transition tests for Slice 1C review fixes. Compiles and passes under `--no-default-features`
//! as well as default features.

#[allow(dead_code)]
mod common;

use std::cell::RefCell;

use common::UiHarness;
use dioxus_core::{Element, EventHandler};
use dioxus_core_macro::component;
use dioxus_signals::{Signal, WritableExt};
use nativeview_abi::{ColorRgba, InteractionEvent, NodeId};
use nativeview_dioxus::prelude::*;
use nativeview_gauge::{Gauge as GaugeTable, GaugeRow};
use nativeview_progress::{Progress as ProgressTable, ProgressRow};
use nativeview_store::{Length, Transaction};
use nativeview_linking::Link;
use nativeview_tables::tables::{Interaction, Layout, Visual};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    encode_form_draft, AdaptiveColor, AdaptivePaint, Button, Form, FormController,
    FormDraftStorage, Gauge, Input, MemoryFormDraftStorage, Progress, Spacer, SurfaceStyleExt,
    Switch, SystemColor, Theme, ThemeProvider, TypedSurfaceStyle, TypedTextStyle,
};
#[cfg(feature = "web-html")]
use nativeview_web_html::{ButtonType, HtmlFormControl, HtmlInvoker, HtmlSemantics, PopoverAction};

fn link_table(href: &'static str) -> TableAttr {
    table_attr::<Link, _>(href.to_owned(), |tx: &mut Transaction<'_>, node: NodeId, h: &String| {
        tx.edit::<Link>(node).href(h);
    })
}

fn z_index_table(z: i32) -> TableAttr {
    table_attr::<Visual, _>(z, |tx: &mut Transaction<'_>, node: NodeId, z: &i32| {
        tx.edit::<Visual>(node).z_index(Some(*z));
    })
}

fn has_listener(h: &UiHarness, id: NodeId, ev: InteractionEvent) -> bool {
    h.surface
        .store()
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(ev))
}

#[test]
fn dynamic_some_to_none_detaches_html_invoker_action_and_nv_table_rows() {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        AllSet,
        PartialClear,
        AllCleared,
    }

    #[component]
    fn App() -> Element {
        let mut phase = use_signal(|| Phase::AllSet);
        let cur = phase();

        let (button_type, name, value, command, commandfor, popovertarget, popovertargetaction) =
            match cur {
                Phase::AllSet => (
                    Some("submit".to_owned()),
                    Some("act".to_owned()),
                    Some("go".to_owned()),
                    Some("show-modal".to_owned()),
                    Some("dlg-1".to_owned()),
                    Some("pop-1".to_owned()),
                    Some("show".to_owned()),
                ),
                Phase::PartialClear => (
                    Some("button".to_owned()),
                    None,
                    None,
                    None,
                    None,
                    Some("pop-1".to_owned()),
                    None,
                ),
                Phase::AllCleared => (None, None, None, None, None, None, None),
            };

        let action = match cur {
            Phase::AllSet | Phase::PartialClear => {
                Some(PressAction::table_only(link_table("nv://dyn-action")))
            }
            Phase::AllCleared => None,
        };
        let extra_table = match cur {
            Phase::AllSet => Some(z_index_table(13)),
            Phase::PartialClear | Phase::AllCleared => None,
        };
        let input_name = match cur {
            Phase::AllSet | Phase::PartialClear => Some("email".to_owned()),
            Phase::AllCleared => None,
        };

        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                pressable {
                    test_id: Some("to-partial".to_owned()),
                    onpress: move |_| phase.set(Phase::PartialClear),
                }
                pressable {
                    test_id: Some("to-cleared".to_owned()),
                    onpress: move |_| phase.set(Phase::AllCleared),
                }
                Button {
                    test_id: Some("dyn-btn".to_owned()),
                    button_type,
                    name,
                    value,
                    command,
                    commandfor,
                    popovertarget,
                    popovertargetaction,
                    action,
                    nv_table: extra_table,
                    "Dynamic"
                }
                Input {
                    test_id: Some("dyn-input".to_owned()),
                    name: input_name,
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    let btn_id = h.find("dyn-btn");
    #[cfg(feature = "web-html")]
    let input_id = h.find("dyn-input");

    assert_eq!(
        h.surface.store().try_row::<Link>(btn_id).expect("action Link").href(),
        "nv://dyn-action"
    );
    assert_eq!(h.surface.store().try_row::<Visual>(btn_id).expect("Visual").z_index(), Some(13));
    #[cfg(feature = "web-html")]
    {
        let inv = h.surface.store().try_row::<HtmlInvoker>(btn_id).expect("HtmlInvoker attached");
        assert_eq!(inv.command(), "show-modal");
        assert_eq!(inv.command_for(), "dlg-1");
        assert_eq!(inv.popover_target(), "pop-1");
        let sem = h
            .surface
            .store()
            .try_row::<HtmlSemantics>(btn_id)
            .expect("HtmlSemantics attached");
        assert_eq!(sem.popover_action(), Some(PopoverAction::Show));
        let fc = h
            .surface
            .store()
            .try_row::<HtmlFormControl>(btn_id)
            .expect("HtmlFormControl attached");
        assert_eq!(fc.button_type(), Some(ButtonType::Submit));
        assert_eq!(fc.name(), "act");
        assert_eq!(fc.value(), "go");
        assert_eq!(
            h.surface
                .store()
                .try_row::<HtmlFormControl>(input_id)
                .expect("input HtmlFormControl")
                .name(),
            "email"
        );
    }

    // Partial clear: command/commandfor/name/value/popovertargetaction/nv_table cleared while
    // popovertarget, button_type, and action remain.
    h.press("to-partial");
    assert_eq!(h.find("dyn-btn"), btn_id);
    assert_eq!(
        h.surface.store().try_row::<Link>(btn_id).expect("retained action Link").href(),
        "nv://dyn-action"
    );
    assert!(
        h.surface.store().try_row::<Visual>(btn_id).and_then(|v| v.z_index()).is_none(),
        "removed caller nv_table must clear Visual::z_index"
    );
    #[cfg(feature = "web-html")]
    {
        let inv = h
            .surface
            .store()
            .try_row::<HtmlInvoker>(btn_id)
            .expect("HtmlInvoker retained for popovertarget");
        assert_eq!(inv.command(), "", "cleared command must reset to empty string");
        assert_eq!(inv.command_for(), "", "cleared commandfor must reset to empty string");
        assert_eq!(inv.popover_target(), "pop-1");
        assert!(
            h.surface.store().try_row::<HtmlSemantics>(btn_id).is_none(),
            "cleared popovertargetaction must detach HtmlSemantics"
        );
        let fc = h
            .surface
            .store()
            .try_row::<HtmlFormControl>(btn_id)
            .expect("HtmlFormControl retained");
        assert_eq!(fc.button_type(), Some(ButtonType::Button));
        assert_eq!(fc.name(), "", "cleared name must reset to empty string");
        assert_eq!(fc.value(), "", "cleared value must reset to empty string");
    }

    // Full Some -> None: all attached capability tables must be detached.
    h.press("to-cleared");
    assert_eq!(h.find("dyn-btn"), btn_id);
    assert!(
        h.surface.store().try_row::<Link>(btn_id).is_none(),
        "removed PressAction must detach Link table"
    );
    #[cfg(feature = "web-html")]
    {
        assert!(
            h.surface.store().try_row::<HtmlInvoker>(btn_id).is_none(),
            "Some -> None must detach HtmlInvoker"
        );
        assert!(
            h.surface.store().try_row::<HtmlFormControl>(btn_id).is_none(),
            "Some -> None must detach HtmlFormControl"
        );
        assert!(
            h.surface.store().try_row::<HtmlSemantics>(btn_id).is_none(),
            "Some -> None must keep HtmlSemantics detached"
        );
        assert!(
            h.surface.store().try_row::<HtmlFormControl>(input_id).is_none(),
            "Input name Some -> None must detach HtmlFormControl"
        );
    }
}

#[test]
fn node_id_stays_stable_across_interactive_loading_and_disabled_transitions() {
    #[derive(Clone, Copy)]
    struct State {
        interactive: bool,
        loading: bool,
        disabled: bool,
    }

    #[component]
    fn App() -> Element {
        let mut st = use_signal(|| State {
            interactive: true,
            loading: false,
            disabled: false,
        });
        let cur = st();

        let btn_handler = cur.interactive.then(|| EventHandler::new(|_| {}));
        let sw_handler = cur.interactive.then(|| EventHandler::new(|_| {}));

        #[cfg(feature = "overlays")]
        let wrapped_btn = rsx! {
            Tooltip {
                content: "Action hint".to_owned(),
                test_id: Some("stable-tip".to_owned()),
                Button {
                    test_id: Some("stable-btn".to_owned()),
                    loading: cur.loading,
                    disabled: cur.disabled,
                    on_press: btn_handler,
                    "Save"
                }
            }
        };
        #[cfg(not(feature = "overlays"))]
        let wrapped_btn = rsx! {
            Button {
                test_id: Some("stable-btn".to_owned()),
                loading: cur.loading,
                disabled: cur.disabled,
                on_press: btn_handler,
                "Save"
            }
        };

        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                pressable {
                    test_id: Some("set-loading".to_owned()),
                    onpress: move |_| st.set(State { interactive: true, loading: true, disabled: false }),
                }
                pressable {
                    test_id: Some("set-disabled".to_owned()),
                    onpress: move |_| st.set(State { interactive: true, loading: false, disabled: true }),
                }
                pressable {
                    test_id: Some("set-inert".to_owned()),
                    onpress: move |_| st.set(State { interactive: false, loading: false, disabled: false }),
                }
                pressable {
                    test_id: Some("set-active".to_owned()),
                    onpress: move |_| st.set(State { interactive: true, loading: false, disabled: false }),
                }
                {wrapped_btn}
                Switch {
                    test_id: Some("stable-sw".to_owned()),
                    checked: false,
                    disabled: cur.disabled,
                    on_change: sw_handler,
                    label: Some("Feature".to_owned()),
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    let btn_id = h.find("stable-btn");
    let sw_id = h.find("stable-sw");
    assert!(has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(has_listener(&h, btn_id, InteractionEvent::KeyDown));
    assert!(has_listener(&h, sw_id, InteractionEvent::Press));
    assert!(has_listener(&h, sw_id, InteractionEvent::KeyDown));

    // Focus the button inside Tooltip, verify tooltip opens, then toggle loading=true:
    // NodeId must stay identical, Press/KeyDown drop, and blur still dismisses the tooltip.
    #[cfg(feature = "overlays")]
    {
        h.focus("stable-btn");
        assert!(h.maybe_find("stable-tip-bubble").is_some(), "focus must open Tooltip");
    }

    h.press("set-loading");
    assert_eq!(h.find("stable-btn"), btn_id, "loading toggle must preserve Button NodeId");
    assert!(!has_listener(&h, btn_id, InteractionEvent::Press), "loading Button drops Press listener");
    assert!(!has_listener(&h, btn_id, InteractionEvent::KeyDown), "loading Button drops KeyDown listener");

    #[cfg(feature = "overlays")]
    {
        assert!(
            has_listener(&h, btn_id, InteractionEvent::Blur),
            "loading Button inside Tooltip must keep onblur listener"
        );
        h.blur("stable-btn");
        assert!(
            h.maybe_find("stable-tip-bubble").is_none(),
            "blurring a loading Button must still dismiss its Tooltip"
        );
    }

    // Disabled transition preserves both Button and Switch NodeIds and detaches input listeners.
    h.press("set-disabled");
    assert_eq!(h.find("stable-btn"), btn_id, "disabled toggle must preserve Button NodeId");
    assert_eq!(h.find("stable-sw"), sw_id, "disabled toggle must preserve Switch NodeId");
    assert!(!has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(!has_listener(&h, sw_id, InteractionEvent::Press));
    assert!(!has_listener(&h, sw_id, InteractionEvent::KeyDown));

    // Inert <-> interactive transitions preserve NodeId on both Button and Switch.
    h.press("set-inert");
    assert_eq!(h.find("stable-btn"), btn_id);
    assert_eq!(h.find("stable-sw"), sw_id);
    assert!(!has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(!has_listener(&h, sw_id, InteractionEvent::Press));

    h.press("set-active");
    assert_eq!(h.find("stable-btn"), btn_id);
    assert_eq!(h.find("stable-sw"), sw_id);
    assert!(has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(has_listener(&h, sw_id, InteractionEvent::Press));
    assert!(has_listener(&h, sw_id, InteractionEvent::KeyDown));
}

#[test]
fn degenerate_numeric_inputs_and_counts_down_behave_deterministically() {
    #[component]
    fn App() -> Element {
        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                Spacer { test_id: Some("sp-neg".to_owned()), min_len_px: Some(-24.0) }
                Spacer { test_id: Some("sp-nan".to_owned()), min_len_px: Some(f32::NAN) }
                Spacer { test_id: Some("sp-inf".to_owned()), min_len_px: Some(f32::INFINITY) }
                Gauge { test_id: Some("g-nan".to_owned()), value: f32::NAN, min: 0.0, max: 1.0 }
                Gauge { test_id: Some("g-inv".to_owned()), value: 5.0, min: 10.0, max: 10.0 }
                Gauge { test_id: Some("g-inf".to_owned()), value: f32::INFINITY, min: 0.0, max: 100.0 }
                Progress { test_id: Some("p-zero".to_owned()), value: 10.0, total: 0.0, counts_down: true }
                Progress { test_id: Some("p-nan".to_owned()), value: f32::NAN, total: 100.0, counts_down: true }
                Progress {
                    test_id: Some("p-down".to_owned()),
                    value: 25.0,
                    total: 100.0,
                    counts_down: true,
                }
            }
        }
    }

    let h = UiHarness::new(App);
    let store = h.surface.store();

    for tid in ["sp-neg", "sp-nan", "sp-inf"] {
        let layout = store.try_row::<Layout>(h.find(tid)).expect("Spacer layout");
        assert_eq!(layout.flex_grow(), 1.0, "{tid} flex_grow");
        assert_eq!(layout.flex_shrink(), 0.0, "{tid} flex_shrink");
        assert_eq!(layout.flex_basis(), Length::points(0.0), "{tid} clamped flex_basis");
    }

    for tid in ["g-nan", "g-inv", "g-inf"] {
        let row = store.try_row::<GaugeTable>(h.find(tid)).expect("Gauge row");
        assert_eq!(row.normalized_fraction(), 0.0, "{tid} normalizes cleanly to 0.0");
    }

    let p_zero = store.try_row::<ProgressTable>(h.find("p-zero")).expect("p-zero");
    assert!(p_zero.counts_down());
    assert_eq!(p_zero.fraction_at(0), Some(0.0));

    let p_nan = store.try_row::<ProgressTable>(h.find("p-nan")).expect("p-nan");
    assert_eq!(p_nan.fraction_at(0), Some(0.0));

    let p_down = store.try_row::<ProgressTable>(h.find("p-down")).expect("p-down");
    assert!(p_down.counts_down());
    assert_eq!(p_down.fraction_at(0), Some(0.75));

    // Bitwise NaN equality keeps TableAttr caching intact.
    let g_nan_a = GaugeRow { value: f32::NAN, ..GaugeRow::default() };
    let g_nan_b = GaugeRow { value: f32::NAN, ..GaugeRow::default() };
    assert_eq!(g_nan_a, g_nan_b);
    let p_nan_a = ProgressRow { value: f32::NAN, total: f32::NAN, ..ProgressRow::default() };
    let p_nan_b = ProgressRow { value: f32::NAN, total: f32::NAN, ..ProgressRow::default() };
    assert_eq!(p_nan_a, p_nan_b);
}

#[test]
fn switch_form_draft_restoration_forwards_to_toggle_action_when_on_change_none() {
    thread_local! {
        static RESTORED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }
    RESTORED.with(|r| r.borrow_mut().clear());

    #[component]
    fn App() -> Element {
        let checked = use_signal(|| false);
        let ctrl: Signal<FormController> = use_signal(|| {
            let mut storage = MemoryFormDraftStorage::new();
            let fields = [("alerts".to_owned(), "on".to_owned())].into_iter().collect();
            let bytes = encode_form_draft(&fields).expect("encode draft");
            storage.save_draft("sw-draft-form", &bytes).expect("save draft");
            let mut c = FormController::with_persistence("sw-draft-form", storage);
            assert!(c.restore_draft());
            c
        });

        let action = ToggleAction::new(link_table("nv://alerts"), move |next| {
            RESTORED.with(|r| r.borrow_mut().push(next));
            let mut sig = checked;
            sig.set(next);
        });

        rsx! {
            ThemeProvider {
                theme: Theme::LIGHT,
                Form {
                    test_id: Some("sw-form".to_owned()),
                    controller: Some(ctrl),
                    Switch {
                        test_id: Some("sw-draft".to_owned()),
                        name: Some("alerts".to_owned()),
                        checked: checked(),
                        action: Some(action),
                        label: Some("Alerts".to_owned()),
                    }
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    // Effects queued during initial mount execute on the next render cycle.
    h.render();
    let recorded = RESTORED.with(|r| r.borrow().clone());
    assert_eq!(
        recorded,
        vec![true],
        "restored draft must invoke ToggleAction when on_change is None"
    );
    let sw_id = h.find("sw-draft");
    assert_eq!(h.raw_str(sw_id, "ariaChecked"), Some("true"));
}

#[test]
fn typed_surface_and_text_style_builders_and_adaptive_detach_transition() {
    // Verify Default + builder methods on TypedSurfaceStyle<AdaptiveColor> and TypedTextStyle<AdaptiveColor>.
    let built_surface = TypedSurfaceStyle::<AdaptiveColor>::default()
        .background(SystemColor::SurfaceElevated)
        .border_width(2.0)
        .border_color(SystemColor::BorderSubtle)
        .border_radius(12.0);
    assert_eq!(built_surface.border_width, 2.0);
    assert_eq!(built_surface.border_color, AdaptiveColor::from(SystemColor::BorderSubtle));

    let built_text = TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0).font_size(18.0);
    assert_eq!(built_text.font_size, 18.0);

    #[component]
    fn App() -> Element {
        let mut use_adaptive = use_signal(|| true);

        let style = if use_adaptive() {
            TypedStyle::new()
                .surface(
                    TypedSurfaceStyle::<AdaptiveColor>::default()
                        .background(SystemColor::SurfaceBase)
                        .border_width(1.0)
                        .border_color(SystemColor::BorderSubtle)
                        .border_radius(8.0),
                )
                .text_style(
                    TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0).font_size(16.0),
                )
        } else {
            TypedStyle::new()
                .surface(TypedSurfaceStyle {
                    background: ColorRgba::rgb(255, 255, 255),
                    border_width: 1.0,
                    border_color: ColorRgba::rgb(200, 200, 200),
                    border_radius: 8.0,
                    opacity: 1.0,
                    box_shadow: None,
                })
                .text_style(TypedTextStyle {
                    color: ColorRgba::rgb(15, 23, 42),
                    font_size: 16.0,
                    font_weight: 400,
                    text_align: TextAlign::Left,
                    opacity: 1.0,
                })
        };

        rsx! {
            ThemeProvider {
                theme: Theme::default(),
                pressable {
                    test_id: Some("to-fixed".to_owned()),
                    onpress: move |_| use_adaptive.set(false),
                }
                text {
                    test_id: Some("adapt-detach".to_owned()),
                    nv_style: style,
                    "Sample"
                }
            }
        }
    }

    let mut h = UiHarness::new(App);
    let node = h.find("adapt-detach");
    assert!(
        h.surface.store().try_row::<AdaptivePaint>(node).is_some(),
        "AdaptiveColor style must attach AdaptivePaint"
    );

    h.press("to-fixed");
    assert!(
        h.surface.store().try_row::<AdaptivePaint>(node).is_none(),
        "transitioning from AdaptiveColor to fixed ColorRgba must detach AdaptivePaint"
    );
}
