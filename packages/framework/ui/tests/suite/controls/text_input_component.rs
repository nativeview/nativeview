//! Direct unit tests for [`nativeview_ui::TextInput`] and [`nativeview_ui::Input`] edge cases:
//! - `InputKind::Hidden <-> InputKind::Text` toggle clearing `Display::None`, `Interaction`,
//!   `tab_index`, and `accessibility_role`
//! - `value_gen` propagation on both `TextInput` and `Input`
//! - `on_composition_start` / `on_composition_update` / `on_composition_end` listeners and dispatch
//! - `disabled`, `read_only`, and `secure && multiline`
//! - `with: ModifierList` chaining onto the exact same node with zero wrapper views

use crate::common;

use std::sync::Mutex;

use common::UiHarness;
use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
use nativeview_reactive::{LocalSignal, Signal};
use nativeview_store::NvTable;
use nativeview_tables::tables::{Accessibility, AriaRole, Display, Interaction, Layout};
use nativeview_text_input::{
    effective_multiline, is_password_input, InputKind, TextInput as TextInputTable, TextInputEvent,
    TextInputEventBufExt, TextInputSpans,
};
use nativeview_ui::{AutoResizeTextarea, Button, Input, ModifierList, NativeTextInput, Theme, ThemeProvider};
use nativeview_view::{component, table_fn, view, View};

#[test]
fn text_input_hidden_and_text_toggle_clears_display_interaction_tab_index_and_role() {
    #[component]
    fn ToggleKindApp() -> impl View {
        let kind = LocalSignal::new(InputKind::Text);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Button(
                    test_id: "toggle-btn",
                    on_press: move |()| {
                        let next = match kind.peek() {
                            InputKind::Text => InputKind::Hidden,
                            _ => InputKind::Text,
                        };
                        kind.set(next);
                    },
                ) {
                    "Toggle"
                }
                NativeTextInput(
                    test_id: "toggle-ti",
                    input_kind: kind,
                    value: "v",
                )
            }
        }
    }

    let mut h = UiHarness::new(|| ToggleKindApp::builder().build());
    let id = h.find("toggle-ti");

    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Text
        );
        assert_ne!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None)
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(inter.focusable());
        assert!(inter.captures_text_keys());
        assert_eq!(inter.tab_index(), Some(0));
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            Some(AriaRole::TextBox)
        );
    }

    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Hidden
        );
        assert_eq!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None)
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(!inter.focusable(), "Hidden must clear focusable");
        assert!(
            !inter.captures_text_keys(),
            "Hidden must clear captures_text_keys"
        );
        assert_eq!(inter.tab_index(), None, "Hidden must clear tab_index");
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            None,
            "Hidden must clear accessibility_role"
        );
    }

    h.press("toggle-btn");
    {
        let store = h.surface.store();
        assert_eq!(
            store.try_row::<TextInputTable>(id).unwrap().input_kind(),
            InputKind::Text
        );
        assert_ne!(
            store.try_row::<Layout>(id).map(|l| l.display()),
            Some(Display::None),
            "Switching Hidden -> Text must clear Display::None"
        );
        let inter = store.try_row::<Interaction>(id).expect("Interaction row");
        assert!(inter.focusable());
        assert!(inter.captures_text_keys());
        assert_eq!(inter.tab_index(), Some(0));
        assert_eq!(
            store.try_row::<Accessibility>(id).and_then(|a| a.role()),
            Some(AriaRole::TextBox)
        );
    }
}

#[test]
fn text_input_and_input_propagate_value_gen() {
    #[component]
    fn ValueGenApp() -> impl View {
        let vgen = Signal::new(3u32);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Button(test_id: "bump-gen", on_press: move |()| vgen.set(42)) { "Bump" }
                NativeTextInput(test_id: "raw-ti", value: "a", value_gen: vgen)
                Input(test_id: "wrapped-input", value: "b", value_gen: move || vgen.get() + 10)
            }
        }
    }

    let mut h = UiHarness::new(|| ValueGenApp::builder().build());
    let raw_id = h.find("raw-ti");
    let wrapped_id = h.find("wrapped-input");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(raw_id)
            .unwrap()
            .value_gen(),
        3
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(wrapped_id)
            .unwrap()
            .value_gen(),
        13
    );

    h.press("bump-gen");
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(raw_id)
            .unwrap()
            .value_gen(),
        42
    );
    assert_eq!(
        h.surface
            .store()
            .try_row::<TextInputTable>(wrapped_id)
            .unwrap()
            .value_gen(),
        52
    );
}

#[test]
fn text_input_composition_listeners_subscribe_and_dispatch_all_three_events() {
    static LOG: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());
    LOG.lock().unwrap().clear();

    #[component]
    fn ImeApp() -> impl View {
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(
                    test_id: "ime-ti",
                    on_composition_start: move |s: String| {
                        LOG.lock().unwrap().push(("start", s));
                    },
                    on_composition_update: move |s: String| {
                        LOG.lock().unwrap().push(("update", s));
                    },
                    on_composition_end: move |s: String| {
                        LOG.lock().unwrap().push(("end", s));
                    },
                )
            }
        }
    }

    let mut h = UiHarness::new(|| ImeApp::builder().build());
    let id = h.find("ime-ti");
    let mask = h
        .surface
        .store()
        .node_events_mask(TextInputTable::slot(), id);
    assert_ne!(mask & TextInputEvent::CompositionStart.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionUpdate.bit(), 0);
    assert_ne!(mask & TextInputEvent::CompositionEnd.bit(), 0);
    assert_eq!(mask & TextInputEvent::Change.bit(), 0);
    assert_eq!(mask & TextInputEvent::Submit.bit(), 0);

    let mut batch = EventBatchBuf::new();
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(1),
        TextInputEvent::CompositionStart,
        "",
    );
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(2),
        TextInputEvent::CompositionUpdate,
        "にほ",
    );
    batch.push_composition(
        SurfaceId::ROOT,
        id,
        TimestampUs(3),
        TextInputEvent::CompositionEnd,
        "日本",
    );
    h.surface.dispatch_events(batch.as_validated());

    assert_eq!(
        LOG.lock().unwrap().as_slice(),
        &[
            ("start", String::new()),
            ("update", "にほ".to_owned()),
            ("end", "日本".to_owned()),
        ]
    );
}

#[test]
fn text_input_disabled_read_only_secure_multiline_and_modifier_chaining() {
    #[component]
    fn FlagsAndChainingApp() -> impl View {
        let chained = ModifierList::new().with(table_fn(|tx, node| {
            let row = nativeview_image::ImageValue {
                alt: "chained-icon".to_owned(),
                ..Default::default()
            };
            row.write(tx, node);
        }));
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(
                    test_id: "disabled-ti",
                    disabled: true,
                    read_only: true,
                    value: "locked",
                )
                NativeTextInput(
                    test_id: "secure-multi-ti",
                    secure: true,
                    multiline: true,
                    value: "secret",
                    with: chained,
                )
            }
        }
    }

    let h = UiHarness::new(|| FlagsAndChainingApp::builder().build());
    let store = h.surface.store();

    let dis_id = h.find("disabled-ti");
    let dis_ti = store
        .try_row::<TextInputTable>(dis_id)
        .expect("disabled TextInput row");
    assert!(dis_ti.read_only());
    let dis_inter = store
        .try_row::<Interaction>(dis_id)
        .expect("disabled Interaction row");
    assert!(
        !dis_inter.focusable(),
        "disabled TextInput must not be focusable"
    );
    assert!(dis_inter.disabled());
    assert_eq!(dis_inter.tab_index(), Some(-1));

    let sec_id = h.find("secure-multi-ti");
    let sec_ti = store
        .try_row::<TextInputTable>(sec_id)
        .expect("secure+multiline TextInput row");
    assert!(sec_ti.secure());
    assert!(sec_ti.multiline());
    assert!(is_password_input(sec_ti));
    assert!(
        !effective_multiline(sec_ti),
        "secure && multiline must resolve to single-line password"
    );
    let chained_img = store
        .try_row::<nativeview_image::Image>(sec_id)
        .expect("chained modifier must land on the exact same TextInput node");
    assert_eq!(chained_img.alt(), "chained-icon");
}

/// Whether a field may show formatted text is settled when it is built: on Web that decides which
/// element it is. Only a field that was never given `spans` is a plain one.
#[test]
fn a_field_is_rich_exactly_when_it_was_given_spans() {
    #[component]
    fn RichApp() -> impl View {
        let none = || None::<TextInputSpans>;
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                NativeTextInput(test_id: "plain", value: "a")
                NativeTextInput(test_id: "rich", value: "a", spans: none)
                Input(test_id: "input-plain", value: "a")
                Input(test_id: "input-rich", value: "a", spans: none)
                AutoResizeTextarea(test_id: "grows-plain", value: "a")
                AutoResizeTextarea(test_id: "grows-rich", value: "a", spans: none)
            }
        }
    }

    let h = UiHarness::new(|| RichApp::builder().build());
    for (field, rich) in [
        ("plain", false),
        ("rich", true),
        ("input-plain", false),
        ("input-rich", true),
        ("grows-plain", false),
        ("grows-rich", true),
    ] {
        let row = h.surface.store().try_row::<TextInputTable>(h.find(field));
        assert_eq!(row.expect("field").rich(), rich, "{field}");
    }
}

#[test]
fn auto_resize_textarea_min_max_rows_scroll_dynamic_type_and_rtl() {
    use nativeview_style::TypedStyle;
    use nativeview_tables::layout_ext::LayoutDirection;
    use nativeview_tables::tables::{Direction, Overflow, Typography, Visual};

    let text_sig_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<String>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let font_sig_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<f32>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let width_sig_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<f32>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let dir_sig_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<LayoutDirection>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let theme_sig_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<Theme>>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));

    let t_slot = text_sig_slot.clone();
    let f_slot = font_sig_slot.clone();
    let w_slot = width_sig_slot.clone();
    let d_slot = dir_sig_slot.clone();
    let th_slot = theme_sig_slot.clone();

    #[component]
    fn RowsApp(
        t_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<String>>>>,
        f_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<f32>>>>,
        w_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<f32>>>>,
        d_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<LayoutDirection>>>>,
        th_slot: std::rc::Rc<std::cell::RefCell<Option<LocalSignal<Theme>>>>,
    ) -> impl View {
        let value = LocalSignal::new(String::new());
        let font_size = LocalSignal::new(16.0f32);
        let width_px = LocalSignal::new(220.0f32);
        let dir = LocalSignal::new(LayoutDirection::Ltr);
        let theme = LocalSignal::new(Theme::LIGHT);
        *t_slot.borrow_mut() = Some(value);
        *f_slot.borrow_mut() = Some(font_size);
        *w_slot.borrow_mut() = Some(width_px);
        *d_slot.borrow_mut() = Some(dir);
        *th_slot.borrow_mut() = Some(theme);

        view! {
            ThemeProvider(theme: theme) {
                Node(style: move || TypedStyle::new().flex_col().width_px(width_px.get())) {
                    AutoResizeTextarea(
                        test_id: "bounded",
                        value: value,
                        min_rows: 2u16,
                        max_rows: 5u16,
                        text_style: move || TypedStyle::new()
                            .font_size(font_size.get())
                            .line_height_ratio(1.5)
                            .direction(dir.get()),
                    )
                    AutoResizeTextarea(
                        test_id: "inverted",
                        value: "",
                        min_rows: 4u16,
                        max_rows: 2u16,
                        text_style: TypedStyle::new().font_size(20.0).line_height_px(25.0),
                    )
                    AutoResizeTextarea(
                        test_id: "unbounded",
                        value: value,
                        text_style: TypedStyle::new().font_size(16.0).line_height_ratio(1.5),
                    )
                    AutoResizeTextarea(
                        test_id: "dynamic-type",
                        value: "",
                        min_rows: 3u16,
                        max_rows: 6u16,
                    )
                }
            }
        }
    }

    let mut h = UiHarness::new(move || {
        RowsApp::builder()
            .t_slot(t_slot)
            .f_slot(f_slot)
            .w_slot(w_slot)
            .d_slot(d_slot)
            .th_slot(th_slot)
            .build()
    });
    let value_sig = text_sig_slot.borrow().expect("value signal");
    let font_sig = font_sig_slot.borrow().expect("font signal");
    let width_sig = width_sig_slot.borrow().expect("width signal");
    let dir_sig = dir_sig_slot.borrow().expect("dir signal");
    let theme_sig = theme_sig_slot.borrow().expect("theme signal");

    let bounded_field = h.find("bounded");
    let bounded_root = h.surface.store().parent(bounded_field).expect("container");
    let inverted_field = h.find("inverted");
    let inverted_root = h.surface.store().parent(inverted_field).expect("container");
    let unbounded_field = h.find("unbounded");
    let unbounded_root = h.surface.store().parent(unbounded_field).expect("container");
    let dt_field = h.find("dynamic-type");
    let dt_root = h.surface.store().parent(dt_field).expect("container");

    // 1. Empty text with min_rows=2, max_rows=5, 16px * 1.5 = 24px/row => laid-out height == 48px.
    {
        let store = h.surface.store();
        let lay = store.try_row::<Layout>(bounded_root).expect("layout");
        assert!((lay.min_height().value() - 48.0).abs() < 0.01);
        assert!((lay.max_height().value() - 120.0).abs() < 0.01);
        assert_eq!(store.try_row::<Visual>(bounded_root).expect("visual").overflow_y(), Overflow::Hidden);
        assert_eq!(store.try_row::<Visual>(bounded_field).expect("visual").overflow_y(), Overflow::Auto);

        let bounded_h = h.backend.layout_of(bounded_root).expect("laid-out bounded").height;
        assert!((bounded_h - 48.0).abs() < 0.5, "empty bounded field must lay out at min_rows=48px, got {bounded_h}");

        // Inverted min=4 > max=2 clamps max up to 4 (both 100px at 25px/row).
        let inv_h = h.backend.layout_of(inverted_root).expect("laid-out inverted").height;
        assert!((inv_h - 100.0).abs() < 0.5, "inverted min/max must lay out at 100px, got {inv_h}");

        // Unbounded leaves min_height/max_height auto and disables internal scroll.
        let unb_lay = store.try_row::<Layout>(unbounded_root).expect("unb layout");
        assert!(unb_lay.min_height().is_auto());
        assert!(unb_lay.max_height().is_auto());
        assert_eq!(store.try_row::<Visual>(unbounded_field).expect("visual").overflow_y(), Overflow::Hidden);
    }

    // 2. Trailing newline opens a new visual row in laid-out height.
    h.surface.in_root_scope(|| value_sig.set("Line 1\nLine 2".to_owned()));
    h.render();
    let h_two_lines = h.backend.layout_of(unbounded_root).expect("two lines").height;
    h.surface.in_root_scope(|| value_sig.set("Line 1\nLine 2\n".to_owned()));
    h.render();
    let h_trailing_nl = h.backend.layout_of(unbounded_root).expect("trailing newline").height;
    assert!(
        h_trailing_nl > h_two_lines,
        "trailing newline must increase laid-out height: two={h_two_lines}, trailing={h_trailing_nl}"
    );

    // 3. Soft wrapping + narrowing container width grows laid-out height.
    h.surface.in_root_scope(|| {
        value_sig.set("The quick brown fox jumps over the lazy dog repeatedly in a narrow column".to_owned());
    });
    h.render();
    let h_wide = h.backend.layout_of(unbounded_root).expect("wide wrapped").height;
    h.surface.in_root_scope(|| width_sig.set(100.0));
    h.render();
    let h_narrow = h.backend.layout_of(unbounded_root).expect("narrow wrapped").height;
    assert!(
        h_narrow > h_wide,
        "narrowing width must wrap onto more rows: wide={h_wide}, narrow={h_narrow}"
    );
    h.surface.in_root_scope(|| width_sig.set(220.0));
    h.render();

    // 4. Rapid paste of 20 lines clamps laid-out height to max_rows=120px, then delete shrinks back to 48px.
    h.surface.in_root_scope(|| value_sig.set(vec!["Paragraph line"; 20].join("\n")));
    h.render();
    let bounded_h = h.backend.layout_of(bounded_root).expect("clamped bounded").height;
    let unbounded_h = h.backend.layout_of(unbounded_root).expect("unbounded 20 lines").height;
    assert!((bounded_h - 120.0).abs() < 0.5, "20 lines must clamp to max_rows=120px, got {bounded_h}");
    assert!(unbounded_h > bounded_h * 2.0);
    h.surface.in_root_scope(|| value_sig.set(String::new()));
    h.render();
    assert!((h.backend.layout_of(bounded_root).expect("shrunk").height - 48.0).abs() < 0.5);

    // 5. Font-size change updates row bounds & laid-out height reactively (24px * 1.5 = 36px/row => min=72, max=180).
    h.surface.in_root_scope(|| font_sig.set(24.0));
    h.render();
    let lay = h.surface.store().try_row::<Layout>(bounded_root).expect("layout");
    assert!((lay.min_height().value() - 72.0).abs() < 0.01 && (lay.max_height().value() - 180.0).abs() < 0.01);
    assert!((h.backend.layout_of(bounded_root).expect("grown").height - 72.0).abs() < 0.5);
    assert!((h.surface.store().try_row::<Typography>(bounded_field).expect("typo").font_size() - 24.0).abs() < 0.01);

    // 6. Dynamic Type (TextScale) change updates theme-driven row bounds reactively.
    let base_dt_min = h.surface.store().try_row::<Layout>(dt_root).expect("dt layout").min_height().value();
    h.surface.in_root_scope(|| theme_sig.set(Theme::LIGHT.apply_trait_text_scale(1.5)));
    h.render();
    let scaled_dt_min = h.surface.store().try_row::<Layout>(dt_root).expect("dt layout").min_height().value();
    assert!(scaled_dt_min > base_dt_min * 1.15);

    // 7. RTL direction propagates via Layout::direction() without breaking row bounds.
    h.surface.in_root_scope(|| dir_sig.set(LayoutDirection::Rtl));
    h.render();
    assert_eq!(h.surface.store().try_row::<Layout>(bounded_field).map(|l| l.direction()), Some(Direction::Rtl));
    let lay = h.surface.store().try_row::<Layout>(bounded_root).expect("layout");
    assert!((lay.min_height().value() - 72.0).abs() < 0.01 && (lay.max_height().value() - 180.0).abs() < 0.01);
}

#[test]
fn native_text_input_and_editor_state_roundtrip_selection_rect_queries() {
    use nativeview_text_input::{TextRectQuery, TextSelectionRect};
    use nativeview_ui::text_editing::TextEditorState;
    type Slot = std::rc::Rc<std::cell::RefCell<Option<TextEditorState>>>;

    let state_slot: Slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let s_slot = state_slot.clone();

    #[component]
    fn RectQueryApp(s_slot: Slot) -> impl View {
        let state = TextEditorState::new("hello @alice".to_owned(), None, None);
        *s_slot.borrow_mut() = Some(state);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {state.bind(NativeTextInput::new().test_id("editor-rect"), |_, _, _, _| None, |_, _, _| false)}
            }
        }
    }

    let mut h = UiHarness::new(move || RectQueryApp::builder().s_slot(s_slot).build());
    let state = state_slot.borrow().expect("editor state");
    let field = h.find("editor-rect");
    // Unrequested editors do NOT subscribe SelectionRect until enable_selection_rect/query_rect.
    let row = h.surface.store().try_row::<TextInputTable>(field).expect("row");
    assert!(!row.listeners().contains(TextInputEvent::SelectionRect));
    assert_eq!(row.rect_query_gen(), 0);

    // Calling query_rect() AFTER bind() lazily installs SelectionRect and writes (6, 6).
    h.surface.in_root_scope(|| state.query_rect(TextRectQuery::Caret(6)));
    h.render();
    let row = h.surface.store().try_row::<TextInputTable>(field).expect("row");
    assert!(row.listeners().contains(TextInputEvent::SelectionRect));
    assert_eq!((row.rect_query_start(), row.rect_query_end(), row.rect_query_gen()), (6, 6, 1));

    // Stale gen=1 response must be rejected once gen=2 is active, and queried_selection_rect clears.
    let g1 = TextSelectionRect { x: 64.0, y: 32.0, width: 2.0, height: 20.0, query_gen: 1, ..TextSelectionRect::default() };
    let mut batch = EventBatchBuf::new();
    batch.push_selection_rect(SurfaceId::ROOT, field, TimestampUs(15), g1);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert_eq!(h.surface.in_root_scope(|| state.queried_selection_rect()), Some(g1));

    h.surface.in_root_scope(|| {
        state.query_rect(TextRectQuery::Range { start: 6, end: 12 });
        assert_eq!(state.queried_selection_rect(), None, "advancing query_rect must clear stale previous answer");
    });
    h.render();
    batch.clear();
    batch.push_selection_rect(SurfaceId::ROOT, field, TimestampUs(20), g1);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert_eq!(h.surface.in_root_scope(|| state.queried_selection_rect()), None);

    // Matching gen=2 populates queried_selection_rect() and detaches the live SelectionRect
    // listener since enable_selection_rect() was not called (no permanent live overhead!).
    let expected = TextSelectionRect { x: 64.0, y: 32.0, width: 48.0, height: 20.0, is_range: true, query_gen: 2, ..TextSelectionRect::default() };
    batch.clear();
    batch.push_selection_rect(SurfaceId::ROOT, field, TimestampUs(42), expected);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert_eq!(h.surface.in_root_scope(|| state.peek_selection_rect()), Some(expected));
    assert_eq!(h.surface.in_root_scope(|| state.queried_selection_rect()), Some(expected));
    assert!(
        !h.surface.store().try_row::<TextInputTable>(field).expect("row").listeners().contains(TextInputEvent::SelectionRect),
        "explicit query must detach SelectionRect listener once answered when live tracking is off"
    );

    // Enabling live tracking re-subscribes SelectionRect and accepts live query_gen=0 reports.
    let live_rect = TextSelectionRect { x: 12.0, y: 8.0, width: 2.0, height: 20.0, query_gen: 0, ..TextSelectionRect::default() };
    h.surface.in_root_scope(|| { let _ = state.enable_selection_rect(); });
    h.render();
    assert!(h.surface.store().try_row::<TextInputTable>(field).expect("row").listeners().contains(TextInputEvent::SelectionRect));
    batch.clear();
    batch.push_selection_rect(SurfaceId::ROOT, field, TimestampUs(50), live_rect);
    h.surface.dispatch_events(batch.as_validated());
    h.render();
    assert_eq!(h.surface.in_root_scope(|| state.live_selection_rect()), Some(live_rect));
    assert_eq!(h.surface.in_root_scope(|| state.queried_selection_rect()), Some(expected));
}
