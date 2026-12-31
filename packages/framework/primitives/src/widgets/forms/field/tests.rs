use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_reactive::Signal;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Accessibility, AriaRelations, FocusRequestToken, Interaction};
use nativeview_view::{ReactiveSurface, Text};

use super::*;

fn described_by_of(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
    let node = surface.store().get_by_test_id(test_id).ok()?;
    let a11y = surface.store().try_row::<Accessibility>(node)?;
    let rel = surface
        .store()
        .resource::<AriaRelations>(a11y.relations())?;
    let d = rel.described_by();
    (!d.is_empty()).then(|| d.to_owned())
}

fn labelled_by_of(surface: &ReactiveSurface, test_id: &str) -> Option<String> {
    let node = surface.store().get_by_test_id(test_id).ok()?;
    let a11y = surface.store().try_row::<Accessibility>(node)?;
    let rel = surface
        .store()
        .resource::<AriaRelations>(a11y.relations())?;
    let l = rel.labelled_by();
    (!l.is_empty()).then(|| l.to_owned())
}

#[test]
fn field_wires_required_disabled_mounted_description_and_conditional_error() {
    let inv_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let req_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let desc_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));

    let inv_cap = Rc::clone(&inv_slot);
    let req_cap = Rc::clone(&req_slot);
    let dis_cap = Rc::clone(&dis_slot);
    let desc_cap = Rc::clone(&desc_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let inv = Signal::new(false);
        let req = Signal::new(true);
        let dis = Signal::new(false);
        let desc = Signal::new(false);
        inv_cap.set(Some(inv));
        req_cap.set(Some(req));
        dis_cap.set(Some(dis));
        desc_cap.set(Some(desc));
        Root::builder()
            .id("email")
            .invalid(inv)
            .required(req)
            .disabled(dis)
            .children(AnyView::new((
                Label::builder()
                    .test_id("f-label")
                    .children(AnyView::new(Text("Email")))
                    .build(),
                Control::builder()
                    .test_id("f-ctrl")
                    .children(AnyView::new(Text("input")))
                    .build(),
                Show::new(desc, move || {
                    Description::builder()
                        .test_id("f-desc")
                        .children(AnyView::new(Text("Work email")))
                        .build()
                }),
                Error::builder()
                    .test_id("f-err")
                    .children(ChildrenFn::new(|| Text("Invalid email")))
                    .build(),
            )))
            .build()
    });

    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let invalid = inv_slot.get().unwrap();
    let required = req_slot.get().unwrap();
    let disabled = dis_slot.get().unwrap();
    let show_desc = desc_slot.get().unwrap();

    // 1. Neither Description nor Error mounted -> aria-describedby is None; required=true, disabled=false.
    let ctrl = surface.store().get_by_test_id("f-ctrl").unwrap();
    let a11y = surface.store().try_row::<Accessibility>(ctrl).unwrap();
    assert!(a11y.required());
    assert!(!a11y.invalid());
    assert!(
        !surface
            .store()
            .try_row::<Interaction>(ctrl)
            .unwrap()
            .disabled()
    );
    assert_eq!(described_by_of(&surface, "f-ctrl"), None);
    assert!(surface.store().get_by_test_id("f-desc").is_err());
    assert!(surface.store().get_by_test_id("f-err").is_err());

    // 2. Mounting Description adds `email-description` to aria-describedby.
    surface.run_in_runtime(|| show_desc.set(true));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("f-desc").is_ok());
    assert_eq!(
        described_by_of(&surface, "f-ctrl").as_deref(),
        Some("email-description")
    );

    // 3. Setting invalid=true and disabled=true mounts Error and updates ARIA + Interaction.
    surface.run_in_runtime(|| {
        invalid.set(true);
        disabled.set(true);
        required.set(false);
    });
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("f-err").is_ok());
    let a11y = surface.store().try_row::<Accessibility>(ctrl).unwrap();
    assert!(a11y.invalid());
    assert!(!a11y.required());
    assert!(
        surface
            .store()
            .try_row::<Interaction>(ctrl)
            .unwrap()
            .disabled()
    );
    assert_eq!(
        described_by_of(&surface, "f-ctrl").as_deref(),
        Some("email-description email-error")
    );

    // 4. Unmounting Description leaves only `email-error` in aria-describedby.
    surface.run_in_runtime(|| show_desc.set(false));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("f-desc").is_err());
    assert_eq!(
        described_by_of(&surface, "f-ctrl").as_deref(),
        Some("email-error")
    );

    // 5. Clearing invalid unmounts Error and clears aria-describedby.
    surface.run_in_runtime(|| invalid.set(false));
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert!(surface.store().get_by_test_id("f-err").is_err());
    assert_eq!(described_by_of(&surface, "f-ctrl"), None);
    assert_eq!(
        labelled_by_of(&surface, "f-ctrl").as_deref(),
        Some("email-label")
    );
}

#[test]
fn field_omits_dangling_idrefs_when_label_or_error_not_mounted() {
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        Root::builder()
            .id("bare")
            .invalid(true)
            .children(AnyView::new(
                Control::builder()
                    .test_id("bare-ctrl")
                    .children(AnyView::new(Text("input")))
                    .build(),
            ))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let ctrl = surface.store().get_by_test_id("bare-ctrl").unwrap();
    assert!(
        surface
            .store()
            .try_row::<Accessibility>(ctrl)
            .unwrap()
            .invalid()
    );
    assert_eq!(labelled_by_of(&surface, "bare-ctrl"), None);
    assert_eq!(described_by_of(&surface, "bare-ctrl"), None);
}

#[test]
fn label_press_focuses_control_and_single_caption_swaps_description_for_error() {
    use nativeview_abi::{EventBatchBuf, TimestampUs};

    let inv_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let dis_slot: Rc<Cell<Option<Signal<bool>>>> = Rc::new(Cell::new(None));
    let inv_cap = Rc::clone(&inv_slot);
    let dis_cap = Rc::clone(&dis_slot);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let inv = Signal::new(false);
        let dis = Signal::new(false);
        inv_cap.set(Some(inv));
        dis_cap.set(Some(dis));
        Root::builder()
            .id("bio")
            .invalid(inv)
            .disabled(dis)
            .single_caption(true)
            .children(AnyView::new((
                Label::builder()
                    .test_id("bio-label")
                    .children(AnyView::new(Text("Bio")))
                    .build(),
                Control::builder()
                    .test_id("bio-ctrl")
                    .children(AnyView::new(
                        Node::new()
                            .test_id("bio-input")
                            .with(table_effect(Prop::Static(true), |tx, n, &f| {
                                tx.edit::<Interaction>(n).focusable(f).tab_index(Some(0));
                            }))
                            .child(Text("input")),
                    ))
                    .build(),
                Description::builder()
                    .test_id("bio-desc")
                    .children(AnyView::new(Text("Max 160 chars")))
                    .build(),
                Error::builder()
                    .test_id("bio-err")
                    .children(ChildrenFn::new(|| Text("Too long")))
                    .build(),
            )))
            .build()
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let label = surface.store().get_by_test_id("bio-label").unwrap();
    let input = surface.store().get_by_test_id("bio-input").unwrap();
    let ctrl = surface.store().get_by_test_id("bio-ctrl").unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(input)
            .unwrap()
            .focus_request(),
        FocusRequestToken::None
    );
    assert_eq!(
        described_by_of(&surface, "bio-ctrl").as_deref(),
        Some("bio-description")
    );

    // Clicking Label advances FocusRequestToken on the real focusable descendant (not wrapper).
    let mut batch = EventBatchBuf::new();
    batch.push_press(SurfaceId::ROOT, label, TimestampUs(1), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(input)
            .unwrap()
            .focus_request(),
        FocusRequestToken::A
    );
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(ctrl)
            .unwrap()
            .focus_request(),
        FocusRequestToken::None
    );
    assert!(
        !surface
            .store()
            .try_row::<Interaction>(input)
            .unwrap()
            .autofocus()
    );

    // Clicking Label a second time advances token again (`A -> B`).
    batch.clear();
    batch.push_press(SurfaceId::ROOT, label, TimestampUs(2), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut headless).unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(input)
            .unwrap()
            .focus_request(),
        FocusRequestToken::B
    );

    // When disabled, clicking Label does NOT advance FocusRequestToken.
    let dis = dis_slot.get().unwrap();
    surface.run_in_runtime(|| dis.set(true));
    surface.commit_to(FrameId(4), &mut headless).unwrap();
    batch.clear();
    batch.push_press(SurfaceId::ROOT, label, TimestampUs(3), 0.0, 0.0);
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(5), &mut headless).unwrap();
    assert_eq!(
        surface
            .store()
            .try_row::<Interaction>(input)
            .unwrap()
            .focus_request(),
        FocusRequestToken::B
    );

    // single_caption mode: invalid swaps aria-describedby cleanly from description to error.
    let inv = inv_slot.get().unwrap();
    surface.run_in_runtime(|| inv.set(true));
    surface.commit_to(FrameId(6), &mut headless).unwrap();
    assert_eq!(
        described_by_of(&surface, "bio-ctrl").as_deref(),
        Some("bio-error")
    );
}
