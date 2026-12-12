//! Headless integration tests for [`super`] (`combobox`).

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, KeyEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_tables::tables::{Accessibility, AriaRelations, AriaTriState, Interaction};
use nativeview_tables::TestIdExt;
use nativeview_text_input::{TextInput as TextInputTable, TextInputEventBufExt};
use nativeview_view::{AnyView, ChildrenFn, ReactiveSurface, Text};

use super::*;

fn active_descendant(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
    let node = surface.store().get_by_test_id(test_id).ok()?;
    let a11y = surface.store().try_row::<Accessibility>(node)?;
    let rel = surface.store().resource::<AriaRelations>(a11y.relations())?;
    let ad = rel.active_descendant();
    (!ad.is_empty()).then(|| ad.to_owned())
}

#[test]
fn combobox_filters_items_conditionally_renders_empty_and_navigates_with_keyboard() {
    let selected: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
    let sel_cb = Rc::clone(&selected);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let sel = Rc::clone(&sel_cb);
        Root::builder()
            .id("lang")
            .default_value(Some("rust".to_owned()))
            .on_value_change(move |v| *sel.borrow_mut() = v)
            .children(AnyView::new((
                Input::builder().test_id("cb-in").build(),
                Trigger::builder()
                    .test_id("cb-trigger")
                    .accessibility_label("Toggle options")
                    .children(AnyView::new(Text("v")))
                    .build(),
                Content::builder()
                    .test_id("cb-list")
                    .children(ChildrenFn::new(|| {
                        (
                            Item::builder()
                                .value("rust")
                                .label("Rust")
                                .test_id("item-rust")
                                .children(ChildrenFn::new(|| Text("Rust")))
                                .build(),
                            Item::builder()
                                .value("zig")
                                .label("Zig")
                                .disabled(true)
                                .test_id("item-zig")
                                .children(ChildrenFn::new(|| Text("Zig")))
                                .build(),
                            Item::builder()
                                .value("swift")
                                .label("Swift")
                                .test_id("item-swift")
                                .children(ChildrenFn::new(|| Text("Swift")))
                                .build(),
                            Empty::builder()
                                .test_id("cb-empty")
                                .children(ChildrenFn::new(|| Text("No matches")))
                                .build(),
                        )
                    }))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    // 1. Root initializes query consistently with `default_value`; Trigger exposes ARIA + keep_focus_on_press.
    let input_node = surface.store().get_by_test_id("cb-in").unwrap();
    let trigger_node = surface.store().get_by_test_id("cb-trigger").unwrap();
    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    let initial_gen = ti.value_gen();
    assert_eq!(ti.value(), "rust");
    assert!(surface.store().get_by_test_id("cb-list").is_err());

    let trig_a11y = surface.store().try_row::<Accessibility>(trigger_node).unwrap();
    assert_eq!(trig_a11y.expanded(), Some(AriaTriState::False));
    let trig_rel = surface
        .store()
        .resource::<AriaRelations>(trig_a11y.relations())
        .expect("trigger aria-controls");
    assert_eq!(trig_rel.controls(), "lang-listbox");
    assert!(
        surface
            .store()
            .try_row::<Interaction>(trigger_node)
            .unwrap()
            .keep_focus_on_press()
    );

    // 2. Pressing Trigger opens popup showing ALL items (unfiltered reopen with default_value); Empty is NOT mounted.
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, trigger_node, TimestampUs(1), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert!(surface.store().get_by_test_id("cb-list").is_ok());
    assert_eq!(
        surface.store().try_row::<Accessibility>(trigger_node).unwrap().expanded(),
        Some(AriaTriState::True)
    );
    assert!(surface.store().get_by_test_id("item-rust").is_ok());
    assert!(surface.store().get_by_test_id("item-swift").is_ok());
    assert!(surface.store().get_by_test_id("cb-empty").is_err());
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-rust")
    );

    // 3. ArrowDown skips disabled "zig" and highlights "swift"; Home/End jump ends.
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(2), "ArrowDown"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-swift")
    );

    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(3), "Home"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-rust")
    );

    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(4), "End"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-swift")
    );

    // 4. Typing a non-matching query unmounts items and mounts Empty.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(5), "zzzz");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("item-rust").is_err());
    assert!(surface.store().get_by_test_id("item-swift").is_err());
    assert!(surface.store().get_by_test_id("cb-empty").is_ok());
    assert_eq!(active_descendant(&surface, "cb-in"), None);

    // 5. Typing "sw" filters to Swift only, hides Empty, and Enter selects it.
    batch.clear();
    batch.push_text_change(SurfaceId::ROOT, input_node, TimestampUs(6), "sw");
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(7), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("item-rust").is_err());
    assert!(surface.store().get_by_test_id("item-swift").is_ok());
    assert!(surface.store().get_by_test_id("cb-empty").is_err());
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-swift")
    );

    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(7), "Enter"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(8), &mut headless).unwrap();
    assert_eq!(selected.borrow().as_deref(), Some("swift"));
    assert!(surface.store().get_by_test_id("cb-list").is_err());
    let ti = surface.store().try_row::<TextInputTable>(input_node).unwrap();
    assert_eq!(ti.value(), "Swift");
    assert!(
        ti.value_gen() > initial_gen,
        "programmatic selection must bump TextInputValue::value_gen"
    );

    // 6. Reopening via ArrowUp highlights the last enabled option ("swift") AND shows ALL options
    // (does not filter out "rust" because the user has not typed since selecting "Swift").
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(8), "ArrowUp"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(9), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("cb-list").is_ok());
    assert!(surface.store().get_by_test_id("item-rust").is_ok());
    assert!(surface.store().get_by_test_id("item-swift").is_ok());
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-swift")
    );

    // Navigating with ArrowDown after ArrowUp-open moves normally (highlight_last_on_open was cleared).
    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(9), "ArrowDown"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(10), &mut headless).unwrap();
    assert_eq!(
        active_descendant(&surface, "cb-in").as_deref(),
        Some("lang-option-rust")
    );

    batch.clear();
    batch.push_key_down(KeyEventInput::new(SurfaceId::ROOT, input_node, TimestampUs(10), "Escape"));
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(11), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("cb-list").is_err());
}
