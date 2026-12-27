//! Lifecycle, detachment, `NodeId` stability, degenerate numeric, form-draft, and adaptive-style
//! transition tests for Slice 1C review fixes. Compiles and passes under `--no-default-features`
//! as well as default features.

#[allow(dead_code)]
use crate::common;

use std::borrow::Cow;
use std::cell::RefCell;

use common::UiHarness;
use nativeview_abi::{ColorRgba, InteractionEvent, NodeId};
use nativeview_gauge::{Gauge as GaugeTable, GaugeValue};
use nativeview_linking::Link;
use nativeview_progress::{Progress as ProgressTable, ProgressValue};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::{Length, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Interaction, Layout, TextAlign, Visual};
#[cfg(feature = "overlays")]
use nativeview_ui::Tooltip;
use nativeview_ui::{
    encode_form_draft, AdaptiveColor, AdaptivePaint, AdaptiveSurfaceStyleExt, Button, Form,
    FormController, FormDraftStorage, Gauge, Input, MemoryFormDraftStorage, PressAction, Progress,
    Spacer, SurfaceStyleExt, Switch, SystemColor, Theme, ThemeProvider, ToggleAction,
    TypedSurfaceStyle, TypedTextStyle,
};
use nativeview_view::{
    table_cleanup, table_fn, view, AnyView, Modifier, Node, Text, View, WhenModifier,
    WhenTableModifier,
};
#[cfg(feature = "web-html")]
use nativeview_web_html::{HtmlFormControl, HtmlInvoker, HtmlSemantics, PopoverAction};

fn link_mod(href: &'static str) -> impl Modifier + 'static {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Link>(node).href(href);
    })
}

fn z_index_mod(z: i32) -> impl Modifier + 'static {
    table_fn(move |tx: &mut Transaction<'_>, node: NodeId| {
        tx.edit::<Visual>(node).z_index(Some(z));
    })
}

fn has_listener(h: &UiHarness, id: NodeId, ev: InteractionEvent) -> bool {
    h.surface
        .store()
        .try_row::<Interaction>(id)
        .is_some_and(|i| i.listeners().contains(ev))
}

#[test]
fn dynamic_some_to_none_detaches_html_invoker_action_and_with_modifier_rows() {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        AllSet,
        PartialClear,
        AllCleared,
    }

    fn app() -> impl View {
        let phase = LocalSignal::new(Phase::AllSet);

        let to_partial = Node::new()
            .test_id("to-partial")
            .on_press(move |_| phase.set(Phase::PartialClear));
        let to_cleared = Node::new()
            .test_id("to-cleared")
            .on_press(move |_| phase.set(Phase::AllCleared));

        let action = PressAction::from_modifier(move || {
            WhenTableModifier::<Link, _, _>::new(
                move || phase.get() != Phase::AllCleared,
                || link_mod("nv://dyn-action"),
            )
        });
        let extra_with = move || WhenModifier::new(
            move || phase.get() == Phase::AllSet,
            || {
                (
                    z_index_mod(13),
                    table_cleanup(|tx, node| {
                        tx.edit::<Visual>(node).z_index(None);
                    }),
                )
            },
        );

        let dyn_btn = Button::builder()
            .test_id("dyn-btn")
            .button_type(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("submit")),
                Phase::PartialClear => Some(Cow::Borrowed("button")),
                Phase::AllCleared => None,
            })
            .name(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("act")),
                Phase::PartialClear | Phase::AllCleared => None,
            })
            .value(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("go")),
                Phase::PartialClear | Phase::AllCleared => None,
            })
            .command(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("show-modal")),
                Phase::PartialClear | Phase::AllCleared => None,
            })
            .commandfor(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("dlg-1")),
                Phase::PartialClear | Phase::AllCleared => None,
            })
            .popovertarget(move || match phase.get() {
                Phase::AllSet | Phase::PartialClear => Some(Cow::Borrowed("pop-1")),
                Phase::AllCleared => None,
            })
            .popovertargetaction(move || match phase.get() {
                Phase::AllSet => Some(Cow::Borrowed("show")),
                Phase::PartialClear | Phase::AllCleared => None,
            })
            .action(action)
            .with(extra_with)
            .children(AnyView::new(Text("Dynamic")))
            .build();

        let dyn_input = Input::builder()
            .test_id("dyn-input")
            .name(move || match phase.get() {
                Phase::AllSet | Phase::PartialClear => Some(Cow::Borrowed("email")),
                Phase::AllCleared => None,
            })
            .build();

        ThemeProvider::builder()
            .theme(Theme::default())
            .children(AnyView::new((to_partial, to_cleared, dyn_btn, dyn_input)))
            .build()
    }

    let mut h = UiHarness::new(app);
    let btn_id = h.find("dyn-btn");
    #[cfg(feature = "web-html")]
    let input_id = h.find("dyn-input");

    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(btn_id)
            .expect("action Link")
            .href(),
        "nv://dyn-action"
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<Visual>(btn_id)
            .expect("Visual")
            .z_index(),
        Some(13)
    );
    #[cfg(feature = "web-html")]
    {
        let inv = h
            .surface
            .store()
            .try_row::<HtmlInvoker>(btn_id)
            .expect("HtmlInvoker attached");
        assert_eq!(inv.command(), "show-modal");
        assert_eq!(inv.command_for(), "dlg-1");
        assert_eq!(inv.popover_target(), "pop-1");
        let sem = h
            .surface
            .store()
            .try_row::<HtmlSemantics>(btn_id)
            .expect("HtmlSemantics attached");
        assert_eq!(sem.popover_action(), Some(PopoverAction::Show));
        let press = h
            .surface
            .store()
            .try_row::<nativeview_button::Pressable>(btn_id)
            .expect("Pressable attached");
        assert_eq!(press.role(), nativeview_button::ButtonRole::Submit);
        let fc = h
            .surface
            .store()
            .try_row::<HtmlFormControl>(btn_id)
            .expect("HtmlFormControl attached");
        assert_eq!(fc.button_type(), None, "button_type lives solely on Pressable::role");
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

    // Partial clear: command/commandfor/name/value/popovertargetaction/with cleared while
    // popovertarget, button_type, and action remain.
    h.press("to-partial");
    assert_eq!(h.find("dyn-btn"), btn_id);
    assert_eq!(
        h.surface
            .store()
            .try_row::<Link>(btn_id)
            .expect("retained action Link")
            .href(),
        "nv://dyn-action"
    );
    assert!(
        h.surface
            .store()
            .try_row::<Visual>(btn_id)
            .and_then(|v| v.z_index())
            .is_none(),
        "removed caller modifier must clear Visual::z_index"
    );
    #[cfg(feature = "web-html")]
    {
        let inv = h
            .surface
            .store()
            .try_row::<HtmlInvoker>(btn_id)
            .expect("HtmlInvoker retained for popovertarget");
        assert_eq!(inv.command(), "", "cleared command must reset to empty string");
        assert_eq!(
            inv.command_for(),
            "",
            "cleared commandfor must reset to empty string"
        );
        assert_eq!(inv.popover_target(), "pop-1");
        assert!(
            h.surface.store().try_row::<HtmlSemantics>(btn_id).is_none(),
            "cleared popovertargetaction must detach HtmlSemantics"
        );
        let press = h
            .surface
            .store()
            .try_row::<nativeview_button::Pressable>(btn_id)
            .expect("Pressable retained");
        assert_eq!(press.role(), nativeview_button::ButtonRole::Button);
        assert!(
            h.surface.store().try_row::<HtmlFormControl>(btn_id).is_none(),
            "cleared name/value must detach HtmlFormControl (button_type lives on Pressable::role)"
        );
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
            h.surface
                .store()
                .try_row::<HtmlFormControl>(btn_id)
                .is_none(),
            "Some -> None must detach HtmlFormControl"
        );
        assert!(
            h.surface.store().try_row::<HtmlSemantics>(btn_id).is_none(),
            "Some -> None must keep HtmlSemantics detached"
        );
        assert!(
            h.surface
                .store()
                .try_row::<HtmlFormControl>(input_id)
                .is_none(),
            "Input name Some -> None must detach HtmlFormControl"
        );
    }
}

#[test]
fn node_id_stays_stable_across_loading_and_disabled_transitions() {
    #[derive(Clone, Copy)]
    struct State {
        loading: bool,
        disabled: bool,
    }

    fn app() -> impl View {
        let st = LocalSignal::new(State {
            loading: false,
            disabled: false,
        });

        let set_loading = Node::new().test_id("set-loading").on_press(move |_| {
            st.set(State {
                loading: true,
                disabled: false,
            });
        });
        let set_disabled = Node::new().test_id("set-disabled").on_press(move |_| {
            st.set(State {
                loading: false,
                disabled: true,
            });
        });
        let set_active = Node::new().test_id("set-active").on_press(move |_| {
            st.set(State {
                loading: false,
                disabled: false,
            });
        });

        let stable_btn = Button::builder()
            .test_id("stable-btn")
            .loading(move || st.get().loading)
            .disabled(move || st.get().disabled)
            .on_press(|()| {})
            .children(AnyView::new(Text("Save")))
            .build();

        #[cfg(feature = "overlays")]
        let wrapped_btn = Tooltip::builder()
            .content("Action hint")
            .test_id("stable-tip")
            .children(AnyView::new(stable_btn))
            .build();
        #[cfg(not(feature = "overlays"))]
        let wrapped_btn = stable_btn;

        let stable_sw = Switch::builder()
            .test_id("stable-sw")
            .checked(false)
            .disabled(move || st.get().disabled)
            .on_change(|_: bool| {})
            .label("Feature")
            .build();

        ThemeProvider::builder()
            .theme(Theme::default())
            .children(AnyView::new((
                set_loading,
                set_disabled,
                set_active,
                wrapped_btn,
                stable_sw,
            )))
            .build()
    }

    let mut h = UiHarness::new(app);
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
        assert!(
            h.maybe_find("stable-tip-bubble").is_some(),
            "focus must open Tooltip"
        );
    }

    h.press("set-loading");
    assert_eq!(
        h.find("stable-btn"),
        btn_id,
        "loading toggle must preserve Button NodeId"
    );
    assert!(
        !has_listener(&h, btn_id, InteractionEvent::Press),
        "loading Button drops Press listener"
    );
    assert!(
        !has_listener(&h, btn_id, InteractionEvent::KeyDown),
        "loading Button drops KeyDown listener"
    );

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
    assert_eq!(
        h.find("stable-btn"),
        btn_id,
        "disabled toggle must preserve Button NodeId"
    );
    assert_eq!(
        h.find("stable-sw"),
        sw_id,
        "disabled toggle must preserve Switch NodeId"
    );
    assert!(!has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(!has_listener(&h, sw_id, InteractionEvent::Press));
    assert!(!has_listener(&h, sw_id, InteractionEvent::KeyDown));

    // Re-enabling preserves NodeId and restores listeners.
    h.press("set-active");
    assert_eq!(h.find("stable-btn"), btn_id);
    assert_eq!(h.find("stable-sw"), sw_id);
    assert!(has_listener(&h, btn_id, InteractionEvent::Press));
    assert!(has_listener(&h, sw_id, InteractionEvent::Press));
    assert!(has_listener(&h, sw_id, InteractionEvent::KeyDown));
}

#[test]
fn degenerate_numeric_inputs_and_counts_down_behave_deterministically() {
    fn app() -> impl View {
        view! {
            ThemeProvider(theme: Theme::default()) {
                Spacer(test_id: "sp-neg", min_len_px: -24.0)
                Spacer(test_id: "sp-nan", min_len_px: f32::NAN)
                Spacer(test_id: "sp-inf", min_len_px: f32::INFINITY)
                Gauge(test_id: "g-nan", value: f32::NAN, min: 0.0, max: 1.0)
                Gauge(test_id: "g-inv", value: 5.0, min: 10.0, max: 10.0)
                Gauge(test_id: "g-inf", value: f32::INFINITY, min: 0.0, max: 100.0)
                Progress(test_id: "p-zero", value: 10.0, total: 0.0, counts_down: true)
                Progress(test_id: "p-nan", value: f32::NAN, total: 100.0, counts_down: true)
                Progress(test_id: "p-down", value: 25.0, total: 100.0, counts_down: true)
            }
        }
    }

    let h = UiHarness::new(app);
    let store = h.surface.store();

    for tid in ["sp-neg", "sp-nan", "sp-inf"] {
        let layout = store.try_row::<Layout>(h.find(tid)).expect("Spacer layout");
        assert_eq!(layout.flex_grow(), 1.0, "{tid} flex_grow");
        assert_eq!(layout.flex_shrink(), 0.0, "{tid} flex_shrink");
        assert_eq!(
            layout.flex_basis(),
            Length::points(0.0),
            "{tid} clamped flex_basis"
        );
    }

    for tid in ["g-nan", "g-inv", "g-inf"] {
        let row = store.try_row::<GaugeTable>(h.find(tid)).expect("Gauge row");
        assert_eq!(
            row.normalized_fraction(),
            0.0,
            "{tid} normalizes cleanly to 0.0"
        );
    }

    let p_zero = store
        .try_row::<ProgressTable>(h.find("p-zero"))
        .expect("p-zero");
    assert!(p_zero.counts_down());
    assert_eq!(p_zero.fraction_at(0), Some(0.0));

    let p_nan = store
        .try_row::<ProgressTable>(h.find("p-nan"))
        .expect("p-nan");
    assert_eq!(p_nan.fraction_at(0), Some(0.0));

    let p_down = store
        .try_row::<ProgressTable>(h.find("p-down"))
        .expect("p-down");
    assert!(p_down.counts_down());
    assert_eq!(p_down.fraction_at(0), Some(0.75));

    // Bitwise NaN equality keeps table diffing intact.
    let g_nan_a = GaugeValue {
        value: f32::NAN,
        ..GaugeValue::default()
    };
    let g_nan_b = GaugeValue {
        value: f32::NAN,
        ..GaugeValue::default()
    };
    assert_eq!(g_nan_a, g_nan_b);
    let p_nan_a = ProgressValue {
        value: f32::NAN,
        total: f32::NAN,
        ..ProgressValue::default()
    };
    let p_nan_b = ProgressValue {
        value: f32::NAN,
        total: f32::NAN,
        ..ProgressValue::default()
    };
    assert_eq!(p_nan_a, p_nan_b);
}

#[test]
fn switch_form_draft_restoration_forwards_to_toggle_action_when_on_change_none() {
    thread_local! {
        static RESTORED: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    }
    RESTORED.with(|r| r.borrow_mut().clear());

    fn app() -> impl View {
        let checked = Signal::new(false);
        let ctrl = LocalSignal::new({
            let mut storage = MemoryFormDraftStorage::new();
            let fields = [("alerts".to_owned(), "on".to_owned())]
                .into_iter()
                .collect();
            let bytes = encode_form_draft(&fields).expect("encode draft");
            storage
                .save_draft("sw-draft-form", &bytes)
                .expect("save draft");
            let mut c = FormController::with_persistence("sw-draft-form", storage);
            assert!(c.restore_draft());
            c
        });

        let action = ToggleAction::new(|| link_mod("nv://alerts"), move |next: bool| {
            RESTORED.with(|r| r.borrow_mut().push(next));
            checked.set(next);
        });

        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Form(test_id: "sw-form", controller: ctrl) {
                    Switch(
                        test_id: "sw-draft",
                        name: "alerts",
                        checked: checked,
                        action: action,
                        label: "Alerts",
                    )
                }
            }
        }
    }

    let mut h = UiHarness::new(app);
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
    // Verify builder methods on TypedSurfaceStyle<AdaptiveColor> and TypedTextStyle<AdaptiveColor>.
    let built_surface = TypedSurfaceStyle::adaptive()
        .background(SystemColor::SurfaceElevated)
        .border_width(2.0)
        .border_color(SystemColor::BorderSubtle)
        .border_radius(12.0);
    assert_eq!(built_surface.border_width, 2.0);
    assert_eq!(
        built_surface.border_color,
        AdaptiveColor::from(SystemColor::BorderSubtle)
    );

    let built_text = TypedTextStyle::adaptive(SystemColor::LabelPrimary, 14.0).font_size(18.0);
    assert_eq!(built_text.font_size, 18.0);

    fn app() -> impl View {
        let use_adaptive = Signal::new(true);

        let style = move || {
            if use_adaptive.get() {
                TypedStyle::new()
                    .adaptive_surface(
                        TypedSurfaceStyle::adaptive()
                            .background(SystemColor::SurfaceBase)
                            .border_width(1.0)
                            .border_color(SystemColor::BorderSubtle)
                            .border_radius(8.0),
                    )
                    .adaptive_text_style(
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
            }
        };

        let to_fixed = Node::new()
            .test_id("to-fixed")
            .on_press(move |_| use_adaptive.set(false));
        let adapt_detach = Text("Sample").test_id("adapt-detach").style(style);

        ThemeProvider::builder()
            .theme(Theme::default())
            .children(AnyView::new((to_fixed, adapt_detach)))
            .build()
    }

    let mut h = UiHarness::new(app);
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
