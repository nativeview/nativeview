//! [`Portal`] and [`PortalTarget`]: what one part of an app declares and another one shows. A content is a [`MountedView`], and
//! this decides where it is shown.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::xxh64;
use nativeview_reactive::{
    LocalSignal, ScopeId, create_child_scope, current_scope_id, on_node_cleanup_in_scope,
    provide_context, provide_context_in_scope, try_use_context,
};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::control::Show;
use crate::control::mounted::MountedView;
use crate::region::RegionId;
use crate::view::{AnyView, View};

/// Names a place. The same key goes to the [`PortalTarget`] and to every [`Portal`] that is shown there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PortalKey(u64);

impl PortalKey {
    /// A key for the whole app, as a constant: `const STATUS: PortalKey = PortalKey::new("status");`. Equal names are equal keys.
    #[must_use]
    pub const fn new(name: &str) -> Self {
        Self(xxh64(name.as_bytes(), 0))
    }

    /// A key that equals no other one, for places that one component keeps to itself.
    #[must_use]
    pub fn unique() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let number = LAST.fetch_add(1, Ordering::Relaxed);
        Self(xxh64(&number.to_le_bytes(), 0x706F_7274_616C))
    }
}

/// Keeps the keys below the current scope to themselves, for example in each half of a window that shows the same page twice.
/// Without it, a key counts for the whole surface.
pub fn provide_portal_scope() {
    provide_context(Places::default());
}

/// How a place shows several contents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PortalShow {
    /// All of them, by [`Portal::order`] and then in the order in which they came.
    #[default]
    All,
    /// Only the one that came last. When it goes, the one before it is there again, with its state.
    Newest,
}

struct Target {
    number: u32,
    contents: RegionId,
    /// Shows its first branch, what stands here while there is nothing else, or nothing.
    rest: RegionId,
    show: PortalShow,
}

struct Content {
    number: u32,
    order: i32,
    view: MountedView,
}

struct Place {
    /// The last one has the contents.
    targets: Vec<Target>,
    contents: Vec<Content>,
    is_there: LocalSignal<bool>,
    last: u32,
}

impl Place {
    fn next(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    /// Puts every content where it belongs now.
    fn arrange(&mut self, cx: &mut MountCx<'_>) {
        self.contents
            .sort_by_key(|content| (content.order, content.number));
        let newest = self.contents.iter().map(|content| content.number).max();
        let target = self.targets.last();
        let mut count = 0;
        for content in &self.contents {
            let place = target
                .filter(|target| target.show == PortalShow::All || newest == Some(content.number));
            if let Some(place) = place {
                // A place inside of a content cannot show that content.
                count += usize::from(content.view.show_in(cx, place.contents, Some(count)));
            } else {
                content.view.take_out(cx);
            }
        }
        for (index, target) in self.targets.iter().enumerate() {
            let has_contents = index + 1 == self.targets.len() && count > 0;
            cx.regions
                .set_switch_active(target.rest, u8::from(has_contents));
        }
    }
}

/// The places of one scope, and what belongs to them.
#[derive(Clone, Default)]
struct Places(Rc<RefCell<HashMap<PortalKey, Place>>>);

impl Places {
    fn current() -> Self {
        try_use_context().unwrap_or_else(|| {
            let places = Self::default();
            provide_context_in_scope(ScopeId::ROOT, places.clone());
            places
        })
    }

    fn with<R>(&self, key: PortalKey, f: impl FnOnce(&mut Place) -> R) -> R {
        let mut places = self.0.borrow_mut();
        f(places.entry(key).or_insert_with(|| Place {
            targets: Vec::new(),
            contents: Vec::new(),
            is_there: LocalSignal::new_in_scope(ScopeId::ROOT, false),
            last: 0,
        }))
    }

    /// Changes what belongs to `key`, and then arranges it anew.
    fn change(
        &self,
        cx: &mut MountCx<'_>,
        key: PortalKey,
        f: impl FnOnce(&mut MountCx<'_>, &mut Place),
    ) {
        let (is_there, signal) = self.with(key, |place| {
            f(cx, place);
            place.arrange(cx);
            (!place.targets.is_empty(), place.is_there)
        });
        signal.set_if_changed(is_there);
    }
}

/// Runs `f` when the current scope ends, before any node goes that the scope has made.
fn before_nodes_go(f: impl FnOnce(&mut MountCx<'_>) + 'static) {
    // The scopes below another one end first.
    if let Some(scope) = create_child_scope(current_scope_id()) {
        on_node_cleanup_in_scope(scope, scope, move |payload, _| {
            let _ = with_mount_cx(payload, f);
        });
    }
}

/// A place that shows what is declared with the same key in a [`Portal`], anywhere on the surface.
///
/// With several places for one key, the one that was mounted last has the contents. When it goes, they move to the one before.
/// They move as they are, with their nodes and their state. So a view that can stand in several places is a [`Portal`] with a
/// [`PortalKey::unique`] and a target in each of them.
///
/// A browser forgets where the elements that move were scrolled to, and which of them had the focus, and loads embedded
/// documents again.
pub struct PortalTarget {
    key: PortalKey,
    show: PortalShow,
    rest: AnyView,
}

impl PortalTarget {
    /// A place for `key`.
    #[must_use]
    pub fn new(key: PortalKey) -> Self {
        Self {
            key,
            show: PortalShow::All,
            rest: AnyView::empty(),
        }
    }

    /// How several contents are shown.
    #[must_use]
    pub const fn show(mut self, show: PortalShow) -> Self {
        self.show = show;
        self
    }

    /// What stands here while no content does.
    #[must_use]
    pub fn otherwise(mut self, view: impl View + 'static) -> Self {
        self.rest = AnyView::new(view);
        self
    }
}

impl View for PortalTarget {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let group = target.push_group(cx);
        let contents = cx.regions.create_child_group(group);
        let (rest, [without, _]) = cx.regions.create_child_switch(group, 0);
        self.rest
            .mount(cx, &mut ChildTarget::region(without, palette));

        let (places, key) = (Places::current(), self.key);
        let number = Rc::new(Cell::new(0));
        let own = Rc::clone(&number);
        places.change(cx, key, |_, place| {
            own.set(place.next());
            place.targets.push(Target {
                number: own.get(),
                contents,
                rest,
                show: self.show,
            });
        });
        before_nodes_go(move |cx| {
            places.change(cx, key, |cx, place| {
                place.targets.retain(|target| target.number != number.get());
                // The nodes around this place go next, and would take along whatever the store still has in them.
                for content in &place.contents {
                    content.view.take_out(cx);
                }
            });
        });
    }
}

/// Shows `view` at the [`PortalTarget`] with the same key.
///
/// The view belongs to where it is declared: it has the contexts and the theme of that place, and ends with it. Focus, reading
/// order and bubbling events follow the place where it is shown. While there is no such place, its nodes wait outside of the
/// tree, and [`Self::otherwise`] stands where the portal is declared.
pub struct Portal {
    key: PortalKey,
    view: AnyView,
    order: i32,
    otherwise: Option<Box<dyn Fn() -> AnyView>>,
}

impl Portal {
    /// Shows `view` at the place for `key`.
    #[must_use]
    pub fn new(key: PortalKey, view: impl View + 'static) -> Self {
        Self {
            key,
            view: AnyView::new(view),
            order: 0,
            otherwise: None,
        }
    }

    /// Its position among the contents of the place. Lower ones stand first.
    #[must_use]
    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// What stands here, where the portal is declared, while there is no place for it.
    #[must_use]
    pub fn otherwise<V: View + 'static>(mut self, view: impl Fn() -> V + 'static) -> Self {
        self.otherwise = Some(Box::new(move || AnyView::new(view())));
        self
    }
}

impl View for Portal {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let here = target.push_group(cx);
        let (places, key) = (Places::current(), self.key);
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        // Before it joins the others: it may have portals of its own.
        let view = MountedView::new(cx, scope, here, palette, self.view);

        let number = Rc::new(Cell::new(0));
        let own = Rc::clone(&number);
        places.change(cx, key, |_, place| {
            own.set(place.next());
            place.contents.push(Content {
                number: own.get(),
                order: self.order,
                view,
            });
        });
        if let Some(otherwise) = self.otherwise {
            let is_there = places.with(key, |place| place.is_there);
            Show::new(move || !is_there.get(), otherwise)
                .mount(cx, &mut ChildTarget::region(here, palette));
        }
        before_nodes_go(move |cx| {
            places.change(cx, key, |cx, place| {
                place
                    .contents
                    .retain(|content| content.number != number.get());
                view.end(cx);
            });
        });
    }
}
