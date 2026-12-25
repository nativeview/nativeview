//! Regression tests for idempotent directional `A11yAction::Expand` / `A11yAction::Collapse`
//! dispatch in `DesktopSession::dispatch_a11y_action`:
//! - `Expand` on collapsed toggles once; a second `Expand` is a no-op (never collapses).
//! - `Collapse` on expanded toggles once; a second `Collapse` or a delayed `Collapse` after an
//!   independent collapse is a no-op (never re-opens).
//! - `Expand`/`Collapse` on a node without an `expanded` state is a no-op.

use std::path::Path;

use nativeview_abi::{
    ColorRgba, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, ValidatedEvents,
};
use nativeview_backend_skia_desktop::{
    A11yAction, DesktopApp, DesktopHostError, DesktopSession, ResolvedA11yAction,
};
use nativeview_engine::Viewport;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, Accessibility, AriaRole, AriaTriState, FlexDirection, Interaction, Layout,
};

struct DisclosureApp {
    store: NodeStore,
    changes: ChangeSet,
    enc: WireEncoder,
    wire: Vec<u8>,
    trigger: NodeId,
    plain_btn: NodeId,
    open: bool,
    press_count: u32,
    dirty: bool,
}

impl DisclosureApp {
    fn new(initial_open: bool) -> Self {
        register_core_tables();
        let mut store = NodeStore::new();
        let mut changes = ChangeSet::default();
        let (trigger, plain_btn) = {
            let mut tx = store.tx();
            let _ = tx.create_at(NodeId::ROOT);
            let trig = tx.create();
            let plain = tx.create();
            tx.edit::<Layout>(NodeId::ROOT)
                .width(Length::points(320.0))
                .height(Length::points(200.0))
                .flex_direction(FlexDirection::Column);
            tx.edit::<Layout>(trig)
                .width(Length::points(160.0))
                .height(Length::points(40.0));
            tx.edit::<Accessibility>(trig)
                .role(Some(AriaRole::Button))
                .label("Details")
                .expanded(Some(if initial_open {
                    AriaTriState::True
                } else {
                    AriaTriState::False
                }));
            tx.edit::<Interaction>(trig)
                .focusable(true)
                .listeners(EventSet::one(InteractionEvent::Press));
            tx.edit::<Layout>(plain)
                .width(Length::points(160.0))
                .height(Length::points(40.0));
            tx.edit::<Accessibility>(plain)
                .role(Some(AriaRole::Button))
                .label("Plain");
            tx.edit::<Interaction>(plain)
                .focusable(true)
                .listeners(EventSet::one(InteractionEvent::Press));
            tx.set_children(NodeId::ROOT, &[trig, plain]);
            tx.commit_into(&mut changes);
            (trig, plain)
        };
        let mut enc = WireEncoder::default();
        let mut wire = Vec::new();
        enc.encode(&store, &changes, &mut wire);
        Self {
            store,
            changes,
            enc,
            wire,
            trigger,
            plain_btn,
            open: initial_open,
            press_count: 0,
            dirty: true,
        }
    }

    fn set_open_directly(&mut self, open: bool) {
        self.open = open;
        {
            let mut tx = self.store.tx();
            tx.edit::<Accessibility>(self.trigger).expanded(Some(if open {
                AriaTriState::True
            } else {
                AriaTriState::False
            }));
            tx.commit_into(&mut self.changes);
        }
        self.wire.clear();
        self.enc.encode(&self.store, &self.changes, &mut self.wire);
        self.dirty = true;
    }
}

impl DesktopApp for DisclosureApp {
    fn generation(&self) -> u64 {
        1
    }

    fn render(&mut self, _frame_id: FrameId) -> &[u8] {
        if !self.dirty {
            return &[];
        }
        self.dirty = false;
        &self.wire
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut handled = false;
        for ev in events.iter() {
            if ev.interaction() == Some(InteractionEvent::Press) {
                self.press_count += 1;
                if ev.node() == self.trigger {
                    let next = !self.open;
                    self.set_open_directly(next);
                }
                handled = true;
            }
        }
        handled
    }

    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool {
        false
    }

    fn reload(&mut self, _path: &Path, _s: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
        Ok(1)
    }
}

#[test]
fn expand_and_collapse_a11y_actions_are_idempotent_against_live_state() {
    let app = DisclosureApp::new(false);
    let trigger = app.trigger;
    let plain_btn = app.plain_btn;
    let mut session = DesktopSession::new(
        app,
        SurfaceId::ROOT,
        Viewport {
            width: 320.0,
            height: 200.0,
            scale_factor: 1.0,
        },
        ColorRgba::WHITE,
        false,
    );
    session.ingest_frame().expect("initial frame");
    assert!(!session.app().open);

    // 1. Expand on collapsed -> opens once.
    let changed = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: trigger,
            action: A11yAction::Expand,
        })
        .expect("expand on collapsed");
    assert!(changed);
    assert!(session.app().open);
    assert_eq!(session.app().press_count, 1);

    // 2. Second queued Expand while already expanded -> no-op (must NOT toggle closed!).
    let changed_again = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: trigger,
            action: A11yAction::Expand,
        })
        .expect("second expand");
    assert!(!changed_again, "second Expand must not toggle an open disclosure");
    assert!(session.app().open);
    assert_eq!(session.app().press_count, 1);

    // 3. Collapse on expanded -> closes once.
    let collapsed = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: trigger,
            action: A11yAction::Collapse,
        })
        .expect("collapse on expanded");
    assert!(collapsed);
    assert!(!session.app().open);
    assert_eq!(session.app().press_count, 2);

    // 4. Second Collapse while already collapsed -> no-op.
    let collapsed_again = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: trigger,
            action: A11yAction::Collapse,
        })
        .expect("second collapse");
    assert!(!collapsed_again, "second Collapse must not re-open a closed disclosure");
    assert!(!session.app().open);
    assert_eq!(session.app().press_count, 2);

    // 5. Independent state change (open -> closed) followed by a delayed Collapse -> stays closed!
    session.app_mut().set_open_directly(true);
    session.ingest_frame().expect("sync open");
    assert!(session.app().open);
    session.app_mut().set_open_directly(false);
    session.ingest_frame().expect("sync closed");
    assert!(!session.app().open);

    let delayed_collapse = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: trigger,
            action: A11yAction::Collapse,
        })
        .expect("delayed collapse");
    assert!(
        !delayed_collapse,
        "delayed Collapse after independent close must not re-open"
    );
    assert!(!session.app().open);
    assert_eq!(session.app().press_count, 2);

    // 6. Expand/Collapse on a button without `expanded` state is a no-op; Click still presses.
    let no_expand = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: plain_btn,
            action: A11yAction::Expand,
        })
        .expect("expand on plain button");
    assert!(!no_expand);
    assert_eq!(session.app().press_count, 2);

    let clicked = session
        .dispatch_a11y_action(ResolvedA11yAction {
            target: plain_btn,
            action: A11yAction::Click,
        })
        .expect("click on plain button");
    assert!(clicked);
    assert_eq!(session.app().press_count, 3);
}
