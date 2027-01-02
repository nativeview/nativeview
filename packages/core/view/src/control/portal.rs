//! [`Portal`] and [`PortalTarget`]: what one part of an app declares and another one shows. A content is a [`MountedView`], and
//! this decides where it is shown.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use nativeview_abi::Key64;
use nativeview_reactive::{
    LocalSignal, ScopeId, Trigger, create_child_scope, create_effect_with_payload_in_scope,
    current_scope_id, dispose_scope, is_scope_active, on_activate_in_scope, on_deactivate_in_scope,
    on_node_cleanup_in_scope, parent_scope_of, provide_context, provide_context_in_scope,
    try_use_context, untrack,
};

use crate::context::{ChildTarget, MountCx, with_mount_cx};
use crate::control::mounted::MountedView;
use crate::region::{RegionChild, RegionId};
use crate::view::{AnyView, View};

/// Names a place. The same key goes to the [`PortalTarget`] and to every [`Portal`] that is shown there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PortalKey(Key64);

impl PortalKey {
    /// A key for the whole app, as a constant: `const STATUS: PortalKey = PortalKey::new("status");`. Equal names are equal keys.
    #[must_use]
    pub const fn new(name: &str) -> Self {
        Self(Key64::of(name))
    }

    /// A key that equals no other one, for places that one component keeps to itself.
    #[must_use]
    pub fn unique() -> Self {
        Self(Key64::unique())
    }
}

/// Keeps the keys below the current scope to themselves, for example in each half of a window that shows the same page twice.
/// Without it, a key counts for the whole surface.
pub fn provide_portal_scope() {
    let shown = Places::current().shown;
    provide_context(Places::new(current_scope_id(), shown));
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
    scope: ScopeId,
    contents: RegionId,
    /// Shows its first branch, what stands here while there is nothing else, or nothing.
    rest: RegionId,
    show: PortalShow,
}

/// Where a content stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    Nowhere,
    /// Where it is declared.
    Home,
    /// At the target with this number.
    Target(u32),
}

struct Content {
    number: u32,
    scope: ScopeId,
    order: i32,
    view: MountedView,
    at: At,
    /// The region where it is declared, for a content that stands there while it has no target.
    home: Option<RegionId>,
    is_placed: Option<LocalSignal<bool>>,
}

/// What belongs to one key, from the first target or content to the last one.
struct Place {
    /// Has the signals and the effect that arranges.
    scope: ScopeId,
    targets: Vec<Target>,
    contents: Vec<Content>,
    /// Asks the effect to arrange, once for everything that changes in a wave.
    changed: Trigger,
    last: u32,
}

impl Place {
    fn next(&mut self) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.last
    }

    /// Where `content` belongs now, before [`PortalShow::Newest`] chooses. `around` has the contents that are around each target.
    ///
    /// What a hidden page offers or declares does not count while its scope is suspended. What it shows within itself stays
    /// there, so that nothing moves when the page returns.
    fn place_of(&self, content: &Content, around: &[Vec<ScopeId>]) -> At {
        let alone = if content.home.is_some() { At::Home } else { At::Nowhere };
        if is_scope_active(content.scope) {
            let mut targets = self.targets.iter().zip(around).rev();
            let fits = targets.find(|(target, around)| {
                is_scope_active(target.scope) && !around.contains(&content.scope)
            });
            return fits.map_or(alone, |(target, _)| At::Target(target.number));
        }
        let is_within = |shown: u32| {
            let mut targets = self.targets.iter();
            targets.any(|target| target.number == shown && !is_scope_active(target.scope))
        };
        match content.at {
            At::Target(shown) if is_within(shown) => content.at,
            _ => alone,
        }
    }

    /// Puts every content where it belongs now. What already stands right is not touched.
    fn arrange(&mut self, cx: &mut MountCx<'_>, shown: &mut Shown) {
        self.contents
            .sort_by_key(|content| (content.order, content.number));
        let around: Vec<_> = self
            .targets
            .iter()
            .map(|target| shown.around(target.scope))
            .collect();
        let mut places: Vec<At> = self
            .contents
            .iter()
            .map(|content| self.place_of(content, &around))
            .collect();
        for target in self
            .targets
            .iter()
            .filter(|target| target.show == PortalShow::Newest)
        {
            let here = At::Target(target.number);
            let numbers = self.contents.iter().map(|content| content.number);
            let newest = numbers
                .zip(&places)
                .filter(|(_, place)| **place == here)
                .map(|(number, _)| number)
                .max();
            for (content, place) in self.contents.iter().zip(&mut places) {
                if *place == here && Some(content.number) != newest {
                    *place = At::Nowhere;
                }
            }
        }
        // From the end: whoever leaves is looked for among the others.
        for (content, place) in self.contents.iter_mut().zip(&places).rev() {
            if content.at != *place {
                shown.0.insert(content.scope, None);
                match (content.at, place) {
                    (At::Nowhere, _) => {}
                    (_, At::Nowhere) => content.view.take_out(cx),
                    _ => content.view.leave(cx),
                }
                content.at = At::Nowhere;
            }
        }
        let mut order: Vec<RegionChild> = Vec::with_capacity(self.contents.len());
        for target in &self.targets {
            order.clear();
            let around = shown.around(target.scope);
            for (content, place) in self.contents.iter_mut().zip(&places) {
                // Two contents that each have the place of the other one cannot both be shown.
                if *place == At::Target(target.number) && !around.contains(&content.scope) {
                    content.at = *place;
                    shown.0.insert(content.scope, Some(target.scope));
                    order.push(content.view.child());
                }
            }
            cx.regions.replace_group_children(target.contents, &order);
            cx.regions
                .set_switch_active(target.rest, u8::from(!order.is_empty()));
        }
        for (content, place) in self.contents.iter_mut().zip(&places) {
            let Some(home) = content.home else { continue };
            let is_home = *place != At::Nowhere && !matches!(content.at, At::Target(_));
            let child = [content.view.child()];
            cx.regions
                .replace_group_children(home, if is_home { &child } else { &[] });
            if is_home {
                content.at = At::Home;
                shown
                    .0
                    .insert(content.scope, parent_scope_of(content.scope));
            }
        }
    }

    /// What the signals of the contents have to say now.
    fn placed(&self) -> Vec<(LocalSignal<bool>, bool)> {
        let contents = self.contents.iter();
        contents
            .filter_map(|content| {
                Some((content.is_placed?, matches!(content.at, At::Target(_))))
            })
            .collect()
    }
}

/// The scope of every content on the surface, and that of the place where it stands.
#[derive(Default)]
struct Shown(HashMap<ScopeId, Option<ScopeId>>);

impl Shown {
    /// The contents around a target, from the inside out, through the places where they are shown themselves.
    fn around(&self, target: ScopeId) -> Vec<ScopeId> {
        let mut around = Vec::new();
        let mut scope = Some(target);
        while let Some(here) = scope {
            scope = match self.0.get(&here) {
                // It cannot be around itself.
                Some(_) if around.contains(&here) => break,
                Some(place) => {
                    around.push(here);
                    *place
                }
                None => parent_scope_of(here),
            };
        }
        around
    }
}

/// The places of one scope, and what belongs to them.
#[derive(Clone)]
struct Places {
    scope: ScopeId,
    /// For the whole surface.
    shown: Rc<RefCell<Shown>>,
    places: Rc<RefCell<HashMap<PortalKey, Place>>>,
}

impl Places {
    fn new(scope: ScopeId, shown: Rc<RefCell<Shown>>) -> Self {
        Self {
            scope,
            shown,
            places: Rc::default(),
        }
    }

    fn current() -> Self {
        try_use_context().unwrap_or_else(|| {
            let places = Self::new(ScopeId::ROOT, Rc::default());
            provide_context_in_scope(ScopeId::ROOT, places.clone());
            places
        })
    }

    /// Takes the next number of `key`, and begins its place with the first one. `None` when everything here has ended.
    fn join(&self, key: PortalKey) -> Option<u32> {
        if let Some(place) = self.places.borrow_mut().get_mut(&key) {
            return Some(place.next());
        }
        let scope = create_child_scope(self.scope)?;
        let changed = Trigger::new_in_scope(scope);
        let mut place = Place {
            scope,
            targets: Vec::new(),
            contents: Vec::new(),
            changed,
            last: 0,
        };
        let number = place.next();
        self.places.borrow_mut().insert(key, place);
        let places = Rc::downgrade(&self.places);
        let shown = Rc::clone(&self.shown);
        create_effect_with_payload_in_scope(scope, move |payload| {
            changed.track();
            let Some(places) = places.upgrade() else {
                return;
            };
            let placed = untrack(|| {
                with_mount_cx(payload, |cx| {
                    let mut places = places.borrow_mut();
                    let place = places.get_mut(&key)?;
                    place.arrange(cx, &mut shown.borrow_mut());
                    Some(place.placed())
                })
            });
            for (signal, is_placed) in placed.flatten().into_iter().flatten() {
                if signal.is_alive() {
                    signal.set_if_changed(is_placed);
                }
            }
        });
        Some(number)
    }

    /// Changes what belongs to `key`, and has it arranged in the same wave.
    fn change(&self, key: PortalKey, f: impl FnOnce(&mut Place)) {
        let mut places = self.places.borrow_mut();
        let Some(place) = places.get_mut(&key) else {
            return;
        };
        f(place);
        if place.targets.is_empty() && place.contents.is_empty() {
            let scope = place.scope;
            places.remove(&key);
            drop(places);
            dispose_scope(scope);
            return;
        }
        let changed = place.changed;
        drop(places);
        changed.notify();
    }

    /// Arranges `key` anew whenever `scope` is suspended or active again.
    fn follow_activity(&self, key: PortalKey, scope: ScopeId) {
        let Some(changed) = self.places.borrow().get(&key).map(|place| place.changed) else {
            return;
        };
        on_activate_in_scope(scope, move || changed.notify());
        on_deactivate_in_scope(scope, move || changed.notify());
    }
}

/// Runs `f` when `scope` ends. In a scope below that of the nodes, this is before any of them goes.
fn before_nodes_go(scope: ScopeId, f: impl FnOnce(&mut MountCx<'_>) + 'static) {
    on_node_cleanup_in_scope(scope, scope, move |payload, _| {
        let _ = with_mount_cx(payload, f);
    });
}

/// A place that shows what is declared with the same key in a [`Portal`], anywhere on the surface.
///
/// With several places for one key, the one that was mounted last has the contents. When it goes, they move to the one before,
/// as they are, with their nodes and their state. So a view that can stand in several places is a [`Portal`] with a
/// [`PortalKey::unique`] and a target in each of them. A place inside of a content does not count for this content.
///
/// While a page is hidden and suspended, in a [`crate::KeepAliveSwitch`] or a router, its places and its contents do not count
/// for the rest of the app.
///
/// What moves keeps its scroll positions, also while it waits without a place. In a browser, an element in it loses the focus,
/// and embedded documents load again.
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
        self.rest = AnyView::passed_on(view);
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
        let Some(scope) = create_child_scope(current_scope_id()) else {
            return;
        };
        let Some(number) = places.join(key) else {
            return;
        };
        places.change(key, |place| {
            place.targets.push(Target {
                number,
                scope,
                contents,
                rest,
                show: self.show,
            });
        });
        places.follow_activity(key, scope);
        before_nodes_go(scope, move |cx| {
            places.change(key, |place| {
                place.targets.retain(|target| target.number != number);
                // The nodes around this place go next, and would take along whatever the store still has in them.
                for content in place.contents.iter_mut().rev() {
                    if content.at == At::Target(number) {
                        places.shown.borrow_mut().0.insert(content.scope, None);
                        content.at = At::Nowhere;
                        content.view.take_out(cx);
                    }
                }
            });
        });
    }
}

/// Shows `view` at the [`PortalTarget`] with the same key.
///
/// The view belongs to where it is declared: it has the contexts and the theme of that place, and ends with it. Focus, reading
/// order and bubbling events follow the place where it is shown. While there is no such place, its nodes wait outside of the
/// tree, or stand where the portal is declared with [`Self::or_here`].
pub struct Portal {
    key: PortalKey,
    view: AnyView,
    order: i32,
    or_here: bool,
    is_placed: Option<LocalSignal<bool>>,
}

impl Portal {
    /// Shows `view` at the place for `key`.
    #[must_use]
    pub fn new(key: PortalKey, view: impl View + 'static) -> Self {
        Self {
            key,
            view: AnyView::passed_on(view),
            order: 0,
            or_here: false,
            is_placed: None,
        }
    }

    /// Its position among the contents of the place. Lower ones stand first.
    #[must_use]
    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// The view stands here, where the portal is declared, while there is no place for it. It is the same view, with its state.
    ///
    /// Behind a newer content of a place with [`PortalShow::Newest`] it waits out of sight.
    #[must_use]
    pub const fn or_here(mut self) -> Self {
        self.or_here = true;
        self
    }

    /// Keeps `signal` at whether the view stands at a [`PortalTarget`], for a view that looks different there, or for something
    /// else that stands here in the meantime.
    #[must_use]
    pub const fn is_placed(mut self, signal: LocalSignal<bool>) -> Self {
        self.is_placed = Some(signal);
        self
    }
}

impl View for Portal {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let palette = target.token_palette();
        let here = target.push_group(cx);
        let (places, key) = (Places::current(), self.key);
        // The number comes first: the view may have portals of its own, which are newer.
        let Some(number) = places.join(key) else {
            return;
        };
        let parent = current_scope_id();
        let (Some(scope), Some(ending)) = (create_child_scope(parent), create_child_scope(parent))
        else {
            return;
        };
        // First, because the view may have places of its own.
        places
            .shown
            .borrow_mut()
            .0
            .insert(scope, self.or_here.then_some(parent));
        let view = MountedView::new(cx, scope, here, palette, self.view);
        let (home, at) = if self.or_here {
            (Some(here), At::Home)
        } else {
            view.take_out(cx);
            (None, At::Nowhere)
        };
        places.change(key, |place| {
            place.contents.push(Content {
                number,
                scope,
                order: self.order,
                view,
                at,
                home,
                is_placed: self.is_placed,
            });
        });
        places.follow_activity(key, scope);
        before_nodes_go(ending, move |cx| {
            places.shown.borrow_mut().0.remove(&scope);
            places.change(key, |place| {
                place.contents.retain(|content| content.number != number);
                view.end(cx);
            });
        });
    }
}
