//! [`ScrollMemory`]: scroll offsets of a view, remembered apart from the view.

use std::cell::RefCell;
use std::rc::Rc;

/// Offset of one scroll container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollPosition {
    /// The container: the same place in the same view, also in another run of the program.
    pub container: u64,
    /// Horizontal offset in logical pixels.
    pub x: f32,
    /// Vertical offset in logical pixels.
    pub y: f32,
}

struct LiveContainer {
    position: ScrollPosition,
    seek: Rc<dyn Fn(f32, f32)>,
    /// It has not said yet that it is at `position`.
    is_on_its_way: bool,
}

/// A way back that a controller has not gone yet.
#[derive(Clone, Copy, PartialEq)]
struct Return {
    /// Where the container is until then. If it is somewhere else, people scrolled it themselves. `None` as long as that is
    /// not known.
    origin: Option<(f64, f64)>,
    target: (f64, f64),
    /// Whether the container has just been built, and not only shows another entry of the history now.
    is_first: bool,
}

#[derive(Default)]
struct Inner {
    live: Vec<LiveContainer>,
    awaited: Vec<ScrollPosition>,
}

/// Scroll offsets of all containers below the scope that provides it as context.
///
/// A router keeps one per screen: [`Self::capture`] before leaving a history entry,
/// [`Self::restore`] when coming back. Containers that are not there yet when the offsets are
/// restored, because their data still loads, get theirs when they mount. One that goes away before
/// it is back leaves its offset to the next one at the same place. Every container with
/// [`ScrollProps`](super::ScrollProps) takes part unless it opts out of `restore_scroll`.
#[derive(Clone, Default)]
pub struct ScrollMemory(Rc<RefCell<Inner>>);

impl ScrollMemory {
    /// Creates an empty memory.
    pub fn new() -> Self {
        Self::default()
    }

    /// The offsets of every container, including those still waited for.
    pub fn capture(&self) -> Vec<ScrollPosition> {
        let inner = self.0.borrow();
        inner.live.iter().map(|c| c.position).chain(inner.awaited.iter().copied()).collect()
    }

    /// Moves live containers to `positions` and keeps the rest for containers that mount later.
    pub fn restore(&self, positions: &[ScrollPosition]) {
        let mut seeks = Vec::new();
        {
            let mut inner = self.0.borrow_mut();
            inner.awaited.clear();
            // On its way to where another entry was.
            for live in &mut inner.live {
                live.is_on_its_way &= positions.contains(&live.position);
            }
            for &position in positions {
                match inner.live.iter_mut().find(|c| c.position.container == position.container) {
                    Some(live) if live.position != position => {
                        live.position = position;
                        live.is_on_its_way = true;
                        seeks.push((Rc::clone(&live.seek), position));
                    }
                    Some(_) => {}
                    None => inner.awaited.push(position),
                }
            }
        }
        for (seek, position) in seeks {
            seek(position.x, position.y);
        }
    }

    /// Connects a controller that owns its scroll commands and persisted state to the enclosing history.
    ///
    /// `read` returns the current offset and how far it can go. It returns `None` as long as neither is known: before the
    /// container has a size or an item, and while it is on its way to where it starts. A place to return to waits until
    /// then, and what `read` returned before is not a place that people went to.
    ///
    /// `returns_itself` says that the controller goes back to where it was with its persisted state. It knows the items
    /// that people saw there, so it is right about the place even if there are others above them now. The memory only
    /// helps if that place is not there yet.
    pub fn bind(
        key: Option<u64>,
        returns_itself: bool,
        read: impl Fn() -> Option<((f64, f64), (f64, f64))> + 'static,
        seek: impl Fn(f64, f64) + 'static,
    ) {
        use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, try_use_context, untrack};
        let Some(container) = key else { return };
        let Some(memory) = try_use_context::<Self>() else { return };
        let read = Rc::new(read);
        let seek = Rc::new(seek);
        let pending = LocalSignal::new(None::<Return>);
        let at = move |(x, y): (f64, f64)| ScrollPosition { container, x: x as f32, y: y as f32 };
        let origin = {
            let read = read.clone();
            move || untrack(|| read()).map(|(now, _)| now)
        };
        let initial = at(origin().unwrap_or_default());
        let request = {
            let origin = origin.clone();
            Rc::new(move |x: f32, y: f32| {
                let target = (f64::from(x), f64::from(y));
                pending.set(Some(Return { origin: origin(), target, is_first: false }));
            })
        };
        if let Some(position) = memory.enter(initial, request) {
            let target = (f64::from(position.x), f64::from(position.y));
            pending.set(Some(Return { origin: origin(), target, is_first: true }));
        }
        let cleanup = memory.clone();
        on_cleanup(move || cleanup.leave(container));

        // A layout pass can grow a list across multiple frames. Once two consecutive
        // layouts agree, clamp to the available range instead of holding a stale seek.
        let bounds = read.clone();
        let clamp = seek.clone();
        let mut last = None;
        let settle = crate::use_frame_loop(move |_| {
            let Some(Return { origin: Some(origin), target, .. }) = pending.peek() else { return false };
            let Some((now, limit)) = bounds() else {
                last = None;
                return false;
            };
            let lim = (limit.0.max(0.0), limit.1.max(0.0));
            let expected = (origin.0.min(lim.0), origin.1.min(lim.1));
            if (now.0 - expected.0).abs() > 0.5 || (now.1 - expected.1).abs() > 0.5 {
                pending.set(None);
                last = None;
                return false;
            }
            if last.replace((expected, target, lim)) != Some((expected, target, lim)) {
                return true;
            }
            last = None;
            pending.set(None);
            clamp(target.0.min(lim.0), target.1.min(lim.1));
            false
        });
        let prev_lim = std::cell::Cell::new(None::<(f64, f64)>);
        create_effect(move || {
            let wanted = pending.get();
            let Some((now @ (x, y), (max_x, max_y))) = read() else { return };
            let lim_x = max_x.max(0.0);
            let lim_y = max_y.max(0.0);
            let last_lim = prev_lim.replace(Some((lim_x, lim_y)));
            let Some(wanted) = wanted else {
                if x.is_finite() && y.is_finite() {
                    memory.moved(at(now));
                }
                return;
            };
            let (tx, ty) = wanted.target;
            let is_there = tx <= lim_x && ty <= lim_y;
            let Some(origin) = wanted.origin else {
                // Now it is known where the list starts, and people did not go there themselves.
                let is_done = wanted.is_first && returns_itself && is_there;
                pending.set((!is_done).then_some(Return { origin: Some(now), ..wanted }));
                return;
            };
            // Dataset shrinks on a same-view route switch can clamp `now` down to `lim`
            // before the new route's items load; treat clamping as non-user movement.
            let expected = (origin.0.min(lim_x), origin.1.min(lim_y));
            let moved_by_user = (now.0 - expected.0).abs() > 0.5 || (now.1 - expected.1).abs() > 0.5;
            let at_target = (now.0 - tx).abs() <= 0.5 && (now.1 - ty).abs() <= 0.5;
            let limit_just_crossed = is_there && last_lim.is_some_and(|(px, py)| px < tx || py < ty);
            if moved_by_user && !(at_target && limit_just_crossed) {
                // User actively dragged/flung (including straight through `target`): cancel
                // pending restore without invoking `seek` so we never kill drag/momentum.
                pending.set(None);
                if x.is_finite() && y.is_finite() {
                    memory.moved(at(now));
                }
            } else if is_there {
                pending.set(None);
                untrack(|| seek(tx, ty));
            } else {
                if expected != origin {
                    pending.set(Some(Return { origin: Some(expected), ..wanted }));
                }
                settle.start();
            }
        });
    }

    /// Adds a container, returning the offset it was waited for with.
    pub(crate) fn enter(
        &self,
        initial: ScrollPosition,
        seek: Rc<dyn Fn(f32, f32)>,
    ) -> Option<ScrollPosition> {
        let mut inner = self.0.borrow_mut();
        let awaited = inner
            .awaited
            .iter()
            .position(|p| p.container == initial.container)
            .map(|i| inner.awaited.swap_remove(i));
        inner.live.retain(|c| c.position.container != initial.container);
        let position = awaited.unwrap_or(initial);
        inner.live.push(LiveContainer { position, seek, is_on_its_way: awaited.is_some() });
        awaited
    }

    /// Notes that `position.container` is there now: it is back, or the user scrolled it.
    pub(crate) fn moved(&self, position: ScrollPosition) {
        let mut inner = self.0.borrow_mut();
        if let Some(live) =
            inner.live.iter_mut().find(|c| c.position.container == position.container)
        {
            live.position = position;
            live.is_on_its_way = false;
        }
    }

    /// Removes a container.
    pub(crate) fn leave(&self, container: u64) {
        let mut inner = self.0.borrow_mut();
        let Some(at) = inner.live.iter().position(|c| c.position.container == container) else { return };
        let gone = inner.live.swap_remove(at);
        if gone.is_on_its_way {
            inner.awaited.push(gone.position);
        }
    }
}
