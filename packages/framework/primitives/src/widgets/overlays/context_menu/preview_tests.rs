//! The lifted `Preview` of the `Custom` menu lies over the trigger it was pressed on.

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_interop::traits::{ContainerSize, PointerKind, TraitOverrides};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_view::{AnyView, ChildrenFn, Node, ReactiveSurface, Text, TraitScope};

use super::{Content, Item, Preview, Root, Trigger};
use crate::presentation::PresentationPolicy;

const VIEWPORT: Viewport = Viewport { width: 393.0, height: 852.0, scale_factor: 1.0 };

fn bubble() -> TypedStyle {
    TypedStyle::new().max_width_px(320.0).padding(12.0)
}

fn message() -> AnyView {
    AnyView::new(Text("The new onboarding is ready to ship. Can you take a last look before Thursday?"))
}

struct Fixture {
    surface: ReactiveSurface,
    headless: HeadlessBackend,
    frame: u64,
}

impl Fixture {
    /// A touch device with a message `x` px from the left and 200 px from the top.
    fn new(x: f32) -> Self {
        Self::in_container(x, (VIEWPORT.width, VIEWPORT.height))
    }

    /// [`Self::new`] in a surface or pane of `size`, smaller than the window.
    fn in_container(x: f32, size: (f32, f32)) -> Self {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let menu = Root::builder()
                .presentation(PresentationPolicy::CUSTOM)
                .children(AnyView::new((
                    Node::new()
                        .style(TypedStyle::new().position_absolute().inset_left_px(x).inset_top_px(200.0))
                        .child(Trigger::builder().test_id("trigger").nv_style(bubble()).children(message()).build()),
                    Preview::builder()
                        .nv_style(bubble())
                        .children(ChildrenFn::new(|| AnyView::new(Node::new().test_id("lifted").child(message()))))
                        .build(),
                    Content::builder()
                        .test_id("content")
                        .children(ChildrenFn::new(|| AnyView::new(Item::builder().children(AnyView::new(Text("Reply"))).build())))
                        .build(),
                )))
                .build();
            let env = TraitOverrides::new()
                .with::<PointerKind>(PointerKind::Coarse)
                .with::<ContainerSize>(ContainerSize::new(size.0, size.1));
            TraitScope::new(env, menu)
        });
        let mut headless = HeadlessBackend::new();
        headless.set_viewport(SurfaceId::ROOT, VIEWPORT);
        let mut f = Self { surface, headless, frame: 0 };
        f.settle();
        f
    }

    /// Commits until measured sizes stop changing the layout.
    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame += 1;
            self.surface.commit_to(FrameId(self.frame), &mut self.headless).unwrap();
            let mut measured = EventBatchBuf::new();
            self.headless.drain_events(&mut measured);
            self.surface.dispatch_events(measured.as_validated());
        }
    }

    fn rect(&self, node: NodeId) -> LayoutRect {
        self.headless.layout_of(node).expect("laid out")
    }

    fn node(&self, test_id: &str) -> NodeId {
        self.surface.store().find_by_test_id(test_id).expect("mounted")
    }

    /// Long-presses the middle of the trigger, which a scroller has moved by `dy` since layout.
    fn open(&mut self, dy: f32) -> (LayoutRect, LayoutRect) {
        let trigger = self.node("trigger");
        let mut seen = self.rect(trigger);
        seen.y += dy;
        let mut batch = EventBatchBuf::new();
        batch.push_context_menu(SurfaceId::ROOT, trigger, TimestampUs(1), seen.x + seen.width * 0.5, seen.y + seen.height * 0.5);
        batch.set_target_local_norm(0, 0.5, 0.5);
        self.surface.dispatch_events(batch.as_validated());
        self.settle();
        let inner = self.node("lifted");
        let preview = self.surface.store().parent(inner).expect("preview slot");
        (seen, self.rect(preview))
    }
}

fn assert_covers(seen: LayoutRect, preview: LayoutRect) {
    let off = [preview.x - seen.x, preview.y - seen.y, preview.width - seen.width, preview.height - seen.height];
    assert!(off.iter().all(|d| d.abs() < 0.51), "preview {preview:?} is not over the trigger {seen:?}");
}

#[test]
fn the_preview_lies_exactly_over_the_trigger() {
    for x in [12.0, 40.0, 61.0] {
        let (seen, preview) = Fixture::new(x).open(0.0);
        assert!(seen.width > 200.0, "the message is a wide bubble: {seen:?}");
        assert_covers(seen, preview);
    }
}

#[test]
fn the_preview_follows_a_trigger_that_was_scrolled() {
    let (seen, preview) = Fixture::new(16.0).open(-120.0);
    assert_covers(seen, preview);
}

/// An embedded surface or a split view: the menu has the whole window, not only its container.
#[test]
fn the_stack_is_kept_inside_the_window_not_the_container() {
    let (seen, preview) = Fixture::in_container(16.0, (393.0, 260.0)).open(0.0);
    assert_covers(seen, preview);
}

/// The stack moves where the screen ends; the page then must not show the message a second time.
#[test]
fn the_trigger_is_hidden_exactly_while_its_preview_is_lifted() {
    use nativeview_tables::tables::Visual;
    let mut f = Fixture::new(16.0);
    let opacity = |f: &Fixture| f.surface.store().try_row::<Visual>(f.node("trigger")).map_or(1.0, |v| v.opacity());
    assert_eq!(opacity(&f), 1.0);
    let (_, preview) = f.open(500.0);
    assert!(preview.y + preview.height < VIEWPORT.height, "moved up to make room for the menu");
    assert_eq!(opacity(&f), 0.0);
    // What a host sends for Escape, Back and a tap outside.
    let stack = f.surface.store().parent(f.node("content")).expect("stack");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, stack, TimestampUs(2), "close", &[]);
    f.surface.dispatch_events(batch.as_validated());
    f.settle();
    assert!(f.surface.store().find_by_test_id("content").is_none(), "closed");
    assert_eq!(opacity(&f), 1.0);
}
