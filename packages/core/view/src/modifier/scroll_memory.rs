//! [`ScrollMemory`]: scroll offsets of a view, remembered apart from the view.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, try_use_context, untrack};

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

/// A list that owns its scroll commands and its persisted state, for [`ScrollMemory::bind`].
pub trait ScrollPlace: 'static {
    /// The offset and how far it can go. `None` as long as neither is known: before the list has a size or an item, and
    /// while it is on its way to where it starts. A place to return to waits until then, and what this returned before is
    /// not a place that people went to.
    fn read(&self) -> Option<((f64, f64), (f64, f64))>;

    /// Goes to an offset.
    fn seek(&self, x: f64, y: f64);

    /// Whether the list went back to where it was itself, with its persisted state. It knows the item that people saw
    /// there, so it is right about the place even if there are fewer items or others above them now.
    fn is_back(&self) -> bool {
        false
    }

    /// Whether a part of the list is empty, for example because its items still load. Then the list goes as near to the place
    /// as it can, and on when there is more, until people scroll it.
    fn is_loading(&self) -> bool {
        false
    }

    /// Whether people scroll the list right now.
    fn is_scrolled(&self) -> bool {
        false
    }
}

/// Moves a container to an offset, or lets it stay where it is if it is still on its way to one.
pub(crate) type Seek = Rc<dyn Fn(Option<(f32, f32)>)>;

struct LiveContainer {
    id: u64,
    container: u64,
    /// Where it is. `None` as long as nobody knows.
    place: Option<(f32, f32)>,
    /// Where it goes to, until it has said that it is there.
    target: Option<(f32, f32)>,
    /// It says itself where it is, as soon as it knows.
    has_word: bool,
    seek: Seek,
}

/// A way back that a list has not gone yet.
#[derive(Clone, Copy, PartialEq)]
struct Return {
    /// Where the list is until then. If it is somewhere else, people scrolled it themselves. `None` as long as that is
    /// not known.
    origin: Option<(f64, f64)>,
    target: (f64, f64),
    /// Whether the list has just been built, and not only shows another entry of the history now.
    is_first: bool,
}

#[derive(Default)]
struct Inner {
    live: Vec<LiveContainer>,
    awaited: Vec<ScrollPosition>,
    last_id: u64,
}

/// Scroll offsets of all containers below the scope that provides it as context.
///
/// A router keeps one per screen: [`Self::capture`] before leaving a history entry,
/// [`Self::restore`] when coming to one. Containers that are not there yet when the offsets are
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

    /// The offsets of every container, including those still waited for. A list that people leave before it knows where it
    /// starts has none.
    pub fn capture(&self) -> Vec<ScrollPosition> {
        let inner = self.0.borrow();
        let live = inner.live.iter().filter_map(|c| {
            let (x, y) = c.target.or(c.place)?;
            Some(ScrollPosition { container: c.container, x, y })
        });
        live.chain(inner.awaited.iter().copied()).collect()
    }

    /// Moves live containers to `positions` and keeps the rest for containers that mount later. What is still on its way
    /// to another place stays where it is.
    pub fn restore(&self, positions: &[ScrollPosition]) {
        let mut seeks = Vec::new();
        {
            let mut inner = self.0.borrow_mut();
            for live in &mut inner.live {
                let wanted = positions.iter().find(|p| p.container == live.container).map(|p| (p.x, p.y));
                let is_right = match wanted {
                    Some(_) => wanted == live.target.or(live.place),
                    None => live.target.is_none(),
                };
                if is_right {
                    continue;
                }
                live.target = wanted.filter(|_| wanted != live.place);
                if wanted.is_none() && live.has_word {
                    live.place = None;
                }
                seeks.push((Rc::clone(&live.seek), wanted));
            }
            let is_live = |p: &&ScrollPosition| inner.live.iter().any(|c| c.container == p.container);
            inner.awaited = positions.iter().filter(|p| !is_live(p)).copied().collect();
        }
        for (seek, place) in seeks {
            seek(place);
        }
    }

    /// Brings `list` back to where it was: in the enclosing history, or to `kept`, which its persisted state knows and
    /// which was too far away when the list was built.
    pub fn bind(key: Option<u64>, kept: Option<(f64, f64)>, list: impl ScrollPlace) {
        let Some(container) = key else { return };
        let memory = try_use_context::<Self>();
        if memory.is_none() && kept.is_none() {
            return;
        }
        let list = Rc::new(list);
        let pending = LocalSignal::new(None::<Return>);
        let seek: Seek = {
            let list = Rc::clone(&list);
            Rc::new(move |place| {
                let origin = untrack(|| list.read()).map(|(now, _)| now);
                let to = |(x, y): (f32, f32)| Return { origin, target: (x.into(), y.into()), is_first: false };
                pending.set(place.map(to));
            })
        };
        let entered = memory.map(|memory| {
            let (id, awaited) = memory.enter(container, None, None, seek);
            let gone = memory.clone();
            on_cleanup(move || gone.leave(id));
            (memory, id, awaited)
        });
        let awaited = entered.as_ref().and_then(|(.., awaited)| awaited.map(|(x, y)| (x.into(), y.into())));
        if let Some(target) = awaited.or(kept) {
            pending.set(Some(Return { origin: None, target, is_first: true }));
        }
        let is_at = move |(x, y): (f64, f64)| {
            if let Some((memory, id, _)) = &entered
                && x.is_finite()
                && y.is_finite()
            {
                memory.moved(*id, (x as f32, y as f32), true);
            }
        };

        // A layout pass can grow a list across multiple frames. Once two consecutive
        // layouts agree, clamp to the available range instead of holding a stale seek.
        let shown = Rc::clone(&list);
        let mut last = None;
        let settle = crate::use_frame_loop(move |_| {
            let Some(Return { origin: Some(origin), target, .. }) = pending.peek() else { return false };
            let Some((now, limit)) = shown.read() else {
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
            shown.seek(target.0.min(lim.0), target.1.min(lim.1));
            false
        });
        let prev_lim = std::cell::Cell::new(None::<(f64, f64)>);
        create_effect(move || {
            let wanted = pending.get();
            let Some((now, (max_x, max_y))) = list.read() else { return };
            let lim_x = max_x.max(0.0);
            let lim_y = max_y.max(0.0);
            let last_lim = prev_lim.replace(Some((lim_x, lim_y)));
            let Some(wanted) = wanted else { return is_at(now) };
            let (tx, ty) = wanted.target;
            let Some(origin) = wanted.origin else {
                // Now it is known where the list starts, unless people have scrolled it already.
                let is_done = untrack(|| list.is_scrolled() || (wanted.is_first && list.is_back()));
                pending.set((!is_done).then_some(Return { origin: Some(now), ..wanted }));
                return;
            };
            let is_there = tx <= lim_x && ty <= lim_y;
            let is_at_same = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() <= 0.5 && (a.1 - b.1).abs() <= 0.5;
            // A list that sticks to its end goes there with every item that comes.
            let is_carried = last_lim.is_some_and(|end| is_at_same(origin, end)) && is_at_same(now, (lim_x, lim_y));
            // Dataset shrinks on a same-view route switch can clamp `now` down to `lim`
            // before the new route's items load; treat clamping as non-user movement.
            let expected = if is_carried { now } else { (origin.0.min(lim_x), origin.1.min(lim_y)) };
            let moved_by_user = !is_at_same(now, expected);
            let at_target = (now.0 - tx).abs() <= 0.5 && (now.1 - ty).abs() <= 0.5;
            let limit_just_crossed = is_there && last_lim.is_some_and(|(px, py)| px < tx || py < ty);
            if moved_by_user && !(at_target && limit_just_crossed) {
                // User actively dragged/flung (including straight through `target`): cancel
                // pending restore without invoking `seek` so we never kill drag/momentum.
                pending.set(None);
                is_at(now);
            } else if is_there {
                pending.set(None);
                untrack(|| list.seek(tx, ty));
            } else {
                let is_loading = untrack(|| list.is_loading());
                let near = if is_loading { (tx.min(lim_x), ty.min(lim_y)) } else { expected };
                if near != origin {
                    pending.set(Some(Return { origin: Some(near), ..wanted }));
                }
                if !is_loading {
                    settle.start();
                } else if !is_at_same(now, near) {
                    untrack(|| list.seek(near.0, near.1));
                }
            }
        });
    }

    /// Adds a container that is at `place` and goes to `target` by itself. One without a place says where it is as soon as it
    /// knows. Returns its number and the offset that it was waited for with, which comes before `target`.
    pub(crate) fn enter(
        &self,
        container: u64,
        place: Option<(f32, f32)>,
        target: Option<(f32, f32)>,
        seek: Seek,
    ) -> (u64, Option<(f32, f32)>) {
        let mut inner = self.0.borrow_mut();
        // The one before may still be there while the next one is built.
        let before = inner.live.iter().position(|c| c.container == container).map(|at| inner.live.swap_remove(at));
        let awaited = match inner.awaited.iter().position(|p| p.container == container) {
            Some(at) => {
                let position = inner.awaited.swap_remove(at);
                Some((position.x, position.y))
            }
            None => before.and_then(|c| c.target),
        };
        inner.last_id += 1;
        let id = inner.last_id;
        let target = awaited.or(target).filter(|target| Some(*target) != place);
        inner.live.push(LiveContainer { id, container, place, target, has_word: place.is_none(), seek });
        (id, awaited)
    }

    /// Notes where a container is. If that `is_final`, it is back, or people scrolled it. If not, it still waits for the
    /// content that it needs to go on.
    pub(crate) fn moved(&self, id: u64, place: (f32, f32), is_final: bool) {
        if let Some(live) = self.0.borrow_mut().live.iter_mut().find(|c| c.id == id) {
            live.place = Some(place);
            live.target = live.target.filter(|_| !is_final);
        }
    }

    /// Notes that a container goes to `target` as soon as there is enough content.
    pub(crate) fn waits(&self, id: u64, target: (f32, f32)) {
        if let Some(live) = self.0.borrow_mut().live.iter_mut().find(|c| c.id == id) {
            live.target = Some(target);
        }
    }

    /// Removes a container.
    pub(crate) fn leave(&self, id: u64) {
        let mut inner = self.0.borrow_mut();
        let Some(at) = inner.live.iter().position(|c| c.id == id) else { return };
        let gone = inner.live.swap_remove(at);
        if let Some((x, y)) = gone.target {
            inner.awaited.push(ScrollPosition { container: gone.container, x, y });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nothing() -> Seek {
        Rc::new(|_| ())
    }

    /// While a view is replaced, both can be there for a moment. The one that goes takes nothing from the other.
    #[test]
    fn the_next_container_can_come_before_the_last_one_goes() {
        let memory = ScrollMemory::new();
        let wanted = ScrollPosition { container: 7, x: 0.0, y: 40.0 };
        memory.restore(&[wanted]);
        let (first, place) = memory.enter(7, None, None, nothing());
        assert_eq!(place, Some((0.0, 40.0)));
        let (second, place) = memory.enter(7, None, None, nothing());
        assert_eq!(place, Some((0.0, 40.0)), "the first one was not there yet");
        memory.leave(first);
        memory.moved(first, (0.0, 1.0), true);
        assert_eq!(memory.capture(), [wanted]);
        memory.moved(second, (0.0, 20.0), false);
        assert_eq!(memory.capture(), [wanted], "it waits for the rest");
        memory.moved(second, (0.0, 90.0), true);
        assert_eq!(memory.capture(), [ScrollPosition { y: 90.0, ..wanted }]);
        // This one was there, so the next one starts where it wants to.
        assert_eq!(memory.enter(7, Some((0.0, 0.0)), Some((0.0, 5.0)), nothing()).1, None);
        assert_eq!(memory.capture(), [ScrollPosition { y: 5.0, ..wanted }]);
    }

    /// What a container was asked for, and what it does when another entry of the history comes.
    #[test]
    fn a_container_goes_only_where_it_is_not() {
        let memory = ScrollMemory::new();
        let asked = Rc::new(RefCell::new(Vec::<Option<(f32, f32)>>::new()));
        let log = Rc::clone(&asked);
        let start = Some((0.0, 0.0));
        let (id, _) = memory.enter(7, start, None, Rc::new(move |place| log.borrow_mut().push(place)));
        let at = |y: f32| [ScrollPosition { container: 7, x: 0.0, y }];
        let went = || std::mem::take(&mut *asked.borrow_mut());
        memory.restore(&[]);
        memory.restore(&at(0.0));
        assert_eq!(went(), [], "it is there");
        memory.restore(&at(800.0));
        memory.restore(&at(800.0));
        assert_eq!(went(), [Some((0.0, 800.0))], "it is on its way there");
        // An entry without a place stays where the container has come to.
        memory.moved(id, (0.0, 100.0), false);
        memory.restore(&[]);
        assert_eq!((went(), memory.capture()), (vec![None], at(100.0).to_vec()));
        // Back again, although it was asked for the same before.
        memory.restore(&at(800.0));
        assert_eq!((went(), memory.capture()), (vec![Some((0.0, 800.0))], at(800.0).to_vec()));
        // The way to one place ends where it is now, which it has nothing to say about.
        memory.restore(&at(100.0));
        assert_eq!((went(), memory.capture()), (vec![Some((0.0, 100.0))], at(100.0).to_vec()));
        memory.leave(id);
        assert_eq!(memory.capture(), [], "it was there");
    }
}
