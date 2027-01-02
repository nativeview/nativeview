//! A surface on a manual work clock, driven one scroll per frame.

use std::cell::Cell;

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, ScrollEventInput, ScrollPrepareEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::ext::frame::{TickDemand, set_work_clock};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Display, Layout, Position, register_core_tables};
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_view::{AnyView, IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{OverscanConfig, Px16};

thread_local! {
    static NOW_US: Cell<u64> = const { Cell::new(0) };
}

thread_local! {
    static PANICKED: Cell<bool> = const { Cell::new(false) };
}

/// Whether `f` panics, also when the surface catches it. A browser build aborts there.
pub fn panics(f: impl FnOnce()) -> bool {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            PANICKED.set(true);
            default(info);
        }));
    });
    PANICKED.set(false);
    f();
    PANICKED.get()
}

pub fn now_us() -> u64 {
    NOW_US.get()
}

pub fn spend(us: u64) {
    NOW_US.set(NOW_US.get() + us);
}

pub struct Host {
    pub surface: ReactiveSurface,
    pub backend: HeadlessBackend,
    frame: u64,
    buf: EventBatchBuf,
}

impl Host {
    pub fn new<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> Self {
        register_core_tables();
        set_work_clock(Some(|| NOW_US.get()));
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(SurfaceId::ROOT, Viewport { width: 400.0, height: 400.0, scale_factor: 1.0 });
        let mut host = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            backend,
            frame: 0,
            buf: EventBatchBuf::new(),
        };
        host.commit();
        host
    }

    pub fn commit(&mut self) {
        self.frame += 1;
        self.surface.commit_to(FrameId(self.frame), &mut self.backend).expect("commit");
    }

    pub fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "no node {tid}");
        found.expect("verified node present")
    }

    /// Reports the laid out sizes of `node` and of what is right in it, as a host does.
    pub fn report_sizes(&mut self, node: NodeId) {
        let store = self.surface.store();
        self.buf.clear();
        for &id in std::iter::once(&node).chain(store.children(node)) {
            if let Some(rect) = self.backend.scene().visual_rect_of(store, id) {
                self.buf.push_resize(SurfaceId::ROOT, id, TimestampUs(self.frame * 16_000), rect.width, rect.height);
            }
        }
        let _ = self.surface.dispatch_events(self.buf.as_validated());
        self.commit();
    }

    /// One frame: the scroll event, then a commit.
    pub fn scroll(&mut self, node: NodeId, x: f32, y: f32) {
        self.scroll_after(16_000, node, x, y);
    }

    pub fn scroll_after(&mut self, us: u64, node: NodeId, x: f32, y: f32) {
        spend(us);
        self.buf.clear();
        self.buf.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs((self.frame + 1) * 16_000),
            x,
            y,
            content_width: 100_000.0,
            content_height: 1_000_000.0,
        });
        let _ = self.surface.dispatch_events(self.buf.as_validated());
        self.commit();
    }

    /// One frame in which the host says that `node` is about to show `[x, y, width, height]`.
    pub fn announce(&mut self, node: NodeId, [x, y, width, height]: [f32; 4]) {
        spend(16_000);
        let timestamp = TimestampUs((self.frame + 1) * 16_000);
        self.buf.clear();
        self.buf.push_scroll_prepare(ScrollPrepareEventInput { surface: SurfaceId::ROOT, node, timestamp, x, y, width, height });
        let _ = self.surface.dispatch_events(self.buf.as_validated());
        self.commit();
    }

    /// Ticks for `us`, whether the surface asks for it or not.
    pub fn tick_for(&mut self, us: u64) {
        for _ in 0..us.div_ceil(16_000) {
            spend(16_000);
            self.surface.tick(0);
            self.commit();
        }
    }

    /// Ticks until the surface asks for no next frame; returns how many it took.
    pub fn settle(&mut self) -> u32 {
        self.tick_while(|demand| demand == TickDemand::NextFrame)
    }

    /// Ticks until nothing is due at all, also not the end of the scroll.
    pub fn rest(&mut self) {
        self.tick_while(|demand| demand != TickDemand::Idle);
    }

    pub fn tick_while(&mut self, more: impl Fn(TickDemand) -> bool) -> u32 {
        for n in 0..500 {
            if !more(self.surface.tick_demand(0)) {
                return n;
            }
            spend(16_000);
            self.surface.tick(0);
            self.commit();
        }
        assert!(!more(self.surface.tick_demand(0)), "never settled");
        500
    }

    /// `(top, text)` of every displayed absolutely positioned slot below `parent`, in node order.
    pub fn slots(&self, parent: NodeId) -> Vec<(f32, String)> {
        let store = self.surface.store();
        store
            .children(parent)
            .iter()
            .filter_map(|&slot| {
                let layout = store.try_row::<Layout>(slot)?;
                (layout.position() == Position::Absolute && layout.display() != Display::None)
                    .then(|| (layout.inset_top().value(), text_of(store, slot)))
            })
            .collect()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        set_work_clock(None);
    }
}

pub fn text_of(store: &nativeview_store::NodeStore, node: NodeId) -> String {
    subtree_text(store, node, TextScope::All)
}

pub const NO_OVERSCAN: OverscanConfig = OverscanConfig {
    base_px16: Px16::ZERO,
    trailing_px16: Px16::ZERO,
    max_leading_px16: Px16::ZERO,
    lookahead_secs: 0.0,
};

/// What apps put into rows and cells: a part that is above the others in it, such as a line that people swipe aside.
pub fn raised(text: String) -> AnyView {
    let style = || TypedStyle::new().position(Position::Relative).z_index(9).width_pct(100.0).height_px(40.0);
    Node::new().style(style).child(Text(text)).into_any_view()
}
